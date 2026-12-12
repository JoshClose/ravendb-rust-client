//! Port of `Raven.Client/Documents/Operations/Replication/PutPullReplicationAsHubOperation.cs`.

use super::PullReplicationDefinition;
use super::update_external_replication::parse_modify_result;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::ongoing_tasks::ModifyOngoingTaskResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;

/// Defines (or, with the hub's `task_id`, updates) a pull replication hub (C#'s
/// `PutPullReplicationAsHubOperation`).
#[derive(Debug, Clone)]
pub struct PutPullReplicationAsHubOperation {
    pull_replication_definition: PullReplicationDefinition,
}

impl PutPullReplicationAsHubOperation {
    /// Port of `PutPullReplicationAsHubOperation(name)`: a hub with the default settings.
    /// Fails when `name` is empty.
    pub fn new(name: impl Into<String>) -> Result<Self> {
        let name = name.into();
        if name.is_empty() {
            return Err(Error::invalid_argument("'name' must have value"));
        }
        Ok(Self {
            pull_replication_definition: PullReplicationDefinition::new(name),
        })
    }

    /// Port of `PutPullReplicationAsHubOperation(pullReplicationDefinition)`. Fails when the
    /// definition has no name.
    pub fn with_definition(pull_replication_definition: PullReplicationDefinition) -> Result<Self> {
        if pull_replication_definition
            .name
            .as_deref()
            .unwrap_or_default()
            .is_empty()
        {
            return Err(Error::invalid_argument("'Name' must have value"));
        }
        Ok(Self {
            pull_replication_definition,
        })
    }
}

impl MaintenanceOperation for PutPullReplicationAsHubOperation {
    type Command = UpdatePullReplicationDefinitionCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(UpdatePullReplicationDefinitionCommand {
            body: RequestBody::json(&self.pull_replication_definition)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /databases/{database}/admin/tasks/pull-replication/hub` (C#'s private
/// `PutPullReplicationAsHubOperation.UpdatePullReplicationDefinitionCommand`, a Raft
/// command).
#[derive(Debug, Clone)]
pub struct UpdatePullReplicationDefinitionCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ModifyOngoingTaskResult>,
}

impl RavenCommand for UpdatePullReplicationDefinitionCommand {
    type Result = ModifyOngoingTaskResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/tasks/pull-replication/hub",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse_modify_result(
            response,
            "the pull replication hub result",
        )?);
        Ok(())
    }

    fn into_result(self) -> ModifyOngoingTaskResult {
        take_result(self.result, "UpdatePullReplicationDefinitionCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
