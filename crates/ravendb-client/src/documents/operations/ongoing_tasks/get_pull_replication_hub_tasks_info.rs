//! Port of
//! `Raven.Client/Documents/Operations/OngoingTasks/GetPullReplicationHubTasksInfoOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::operations::replication::PullReplicationDefinitionAndCurrentConnections;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// Reads a hub (pull replication) definition and the sinks connected to it (C#'s
/// `GetPullReplicationTasksInfoOperation`).
#[derive(Debug, Clone)]
pub struct GetPullReplicationTasksInfoOperation {
    task_id: i64,
}

impl GetPullReplicationTasksInfoOperation {
    /// Port of `GetPullReplicationTasksInfoOperation(taskId)`: the hub's task id.
    pub fn new(task_id: i64) -> Self {
        Self { task_id }
    }
}

impl MaintenanceOperation for GetPullReplicationTasksInfoOperation {
    type Command = GetPullReplicationTasksInfoCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetPullReplicationTasksInfoCommand::new(self.task_id))
    }
}

/// `GET /databases/{database}/tasks/pull-replication/hub?key=…` (C#'s internal
/// `GetPullReplicationTasksInfoOperation.GetPullReplicationTasksInfoCommand`).
#[derive(Debug, Clone)]
pub struct GetPullReplicationTasksInfoCommand {
    task_id: i64,
    selected_node_tag: Option<String>,
    result: Option<PullReplicationDefinitionAndCurrentConnections>,
}

impl GetPullReplicationTasksInfoCommand {
    /// Port of `GetPullReplicationTasksInfoCommand(taskId)`.
    pub fn new(task_id: i64) -> Self {
        Self {
            task_id,
            selected_node_tag: None,
            result: None,
        }
    }

    /// Port of `GetPullReplicationTasksInfoCommand(taskId, nodeTag)`: asks the given node.
    pub fn on_node(task_id: i64, node_tag: impl Into<String>) -> Self {
        Self {
            selected_node_tag: Some(node_tag.into()),
            ..Self::new(task_id)
        }
    }
}

impl RavenCommand for GetPullReplicationTasksInfoCommand {
    /// `None` when the server sent no body.
    type Result = Option<PullReplicationDefinitionAndCurrentConnections>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/tasks/pull-replication/hub?key={}",
            node.url, node.database, self.task_id
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        if let Some(response) = response {
            self.result =
                Some(serde_json::from_slice(response).map_err(|e| {
                    Error::deserialization("the pull replication hub information", e)
                })?);
        }
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.selected_node_tag.as_deref()
    }
}
