//! Port of `Raven.Client/ServerWide/Operations/OngoingTasks/ServerWideExternalReplication.cs`,
//! `GetServerWideExternalReplicationOperation.cs`,
//! `GetServerWideExternalReplicationsOperation.cs` and
//! `PutServerWideExternalReplicationOperation.cs`.

use super::tasks::{is_excluded, parse_single_task, parse_tasks, tasks_url};
use super::{OngoingTaskType, ServerWideTaskResponse};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `ServerWideExternalReplication`: an external replication defined for every
/// database of the server (but the excluded ones).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ServerWideExternalReplication {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `TaskId`.
    #[serde(default)]
    pub task_id: i64,
    /// Port of `Name`: the task name (the server picks one if it's missing).
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `MentorNode`: the node that should run the task.
    #[serde(default)]
    pub mentor_node: Option<String>,
    /// Port of `PinToMentorNode`: run only on the mentor node.
    #[serde(default)]
    pub pin_to_mentor_node: bool,
    /// Port of `DelayReplicationFor`: delay replication by this long.
    #[serde(default, with = "crate::serde::time_span")]
    pub delay_replication_for: Duration,
    /// Port of `TopologyDiscoveryUrls`: the URLs of the destination cluster.
    #[serde(default)]
    pub topology_discovery_urls: Option<Vec<String>>,
    /// Port of `ExcludedDatabases`: databases that don't get the task.
    #[serde(default)]
    pub excluded_databases: Option<Vec<String>>,
}

impl ServerWideExternalReplication {
    /// A replication to the cluster at `topology_discovery_urls`.
    pub fn new<I, S>(topology_discovery_urls: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            topology_discovery_urls: Some(
                topology_discovery_urls
                    .into_iter()
                    .map(Into::into)
                    .collect(),
            ),
            ..Self::default()
        }
    }

    /// Port of `GetDefaultTaskName`.
    pub fn default_task_name(&self) -> String {
        format!(
            "External Replication to {}",
            self.topology_discovery_urls
                .as_deref()
                .unwrap_or_default()
                .join(",")
        )
    }

    /// Port of `ServerWideExtensions.IsExcluded`: whether the database doesn't get the task
    /// (case-insensitive).
    pub fn is_excluded(&self, database_name: &str) -> bool {
        is_excluded(self.excluded_databases.as_deref(), database_name)
    }
}

/// Gets every server-wide external replication (C#'s
/// `GetServerWideExternalReplicationsOperation`). `None` if the server sent nothing.
#[derive(Debug, Clone, Default)]
pub struct GetServerWideExternalReplicationsOperation;

impl GetServerWideExternalReplicationsOperation {
    /// Port of `GetServerWideExternalReplicationsOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl ServerOperation for GetServerWideExternalReplicationsOperation {
    type Command = GetServerWideExternalReplicationsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetServerWideExternalReplicationsCommand> {
        Ok(GetServerWideExternalReplicationsCommand { result: None })
    }
}

/// `GET /admin/configuration/server-wide/tasks?type=Replication` (C#'s private
/// `GetServerWideExternalReplicationsCommand`).
#[derive(Debug, Clone)]
pub struct GetServerWideExternalReplicationsCommand {
    result: Option<Vec<ServerWideExternalReplication>>,
}

impl RavenCommand for GetServerWideExternalReplicationsCommand {
    type Result = Option<Vec<ServerWideExternalReplication>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(tasks_url(
            node,
            &OngoingTaskType::Replication,
            None,
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_tasks(response, "the server-wide external replications")?;
        Ok(())
    }

    fn into_result(self) -> Option<Vec<ServerWideExternalReplication>> {
        self.result
    }
}

/// Gets a server-wide external replication by name (C#'s
/// `GetServerWideExternalReplicationOperation`). `None` if there is no such task.
#[derive(Debug, Clone)]
pub struct GetServerWideExternalReplicationOperation {
    name: String,
}

impl GetServerWideExternalReplicationOperation {
    /// Port of `GetServerWideExternalReplicationOperation(name)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl ServerOperation for GetServerWideExternalReplicationOperation {
    type Command = GetServerWideExternalReplicationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetServerWideExternalReplicationCommand> {
        Ok(GetServerWideExternalReplicationCommand {
            name: self.name.clone(),
            result: None,
        })
    }
}

/// `GET /admin/configuration/server-wide/tasks?type=Replication&name=…` (C#'s private
/// `GetServerWideExternalReplicationCommand`).
#[derive(Debug, Clone)]
pub struct GetServerWideExternalReplicationCommand {
    name: String,
    result: Option<ServerWideExternalReplication>,
}

impl RavenCommand for GetServerWideExternalReplicationCommand {
    type Result = Option<ServerWideExternalReplication>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(tasks_url(
            node,
            &OngoingTaskType::Replication,
            Some(&self.name),
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_single_task(response, "the server-wide external replication")?;
        Ok(())
    }

    fn into_result(self) -> Option<ServerWideExternalReplication> {
        self.result
    }
}

/// Adds or updates a server-wide external replication (C#'s
/// `PutServerWideExternalReplicationOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideExternalReplicationOperation {
    configuration: ServerWideExternalReplication,
}

impl PutServerWideExternalReplicationOperation {
    /// Port of `PutServerWideExternalReplicationOperation(configuration)`.
    pub fn new(configuration: ServerWideExternalReplication) -> Self {
        Self { configuration }
    }
}

impl ServerOperation for PutServerWideExternalReplicationOperation {
    type Command = PutServerWideExternalReplicationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutServerWideExternalReplicationCommand> {
        Ok(PutServerWideExternalReplicationCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /admin/configuration/server-wide/external-replication` (C#'s private
/// `PutServerWideExternalReplicationCommand`).
#[derive(Debug, Clone)]
pub struct PutServerWideExternalReplicationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ServerWideTaskResponse>,
}

impl RavenCommand for PutServerWideExternalReplicationCommand {
    type Result = ServerWideTaskResponse;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/admin/configuration/server-wide/external-replication",
            node.url
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the server-wide task response")?);
        Ok(())
    }

    fn into_result(self) -> ServerWideTaskResponse {
        take_result(self.result, "PutServerWideExternalReplicationCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers() {
        let mut replication = ServerWideExternalReplication::new(["http://a", "http://b"]);
        assert_eq!(
            replication.default_task_name(),
            "External Replication to http://a,http://b"
        );
        replication.excluded_databases = Some(vec!["Db".into()]);
        assert!(replication.is_excluded("db"));
    }

    #[test]
    fn reads_the_responses() {
        let mut command = GetServerWideExternalReplicationOperation::new("r")
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(br#"{"Results":[{"Name":"r","TaskId":3,"DelayReplicationFor":"00:00:10","TopologyDiscoveryUrls":["http://a"],"ExcludedDatabases":null}]}"#),
                false,
            )
            .unwrap();
        let replication = command.into_result().unwrap();
        assert_eq!(replication.task_id, 3);
        assert_eq!(replication.delay_replication_for, Duration::from_secs(10));

        let mut command = PutServerWideExternalReplicationOperation::new(replication)
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(Some(br#"{"Name":"r","RaftCommandIndex":9}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, 9);
    }
}
