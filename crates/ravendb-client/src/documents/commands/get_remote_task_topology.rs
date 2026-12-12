//! Port of `Raven.Client/Documents/Commands/GetRemoteTaskTopologyCommand.cs` (internal in
//! C#).

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;
use serde::Deserialize;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// `GET /info/remote-task/topology?database=…&remote-task=…&groupId=…&tag=…`, with a 15
/// second timeout: the URLs of the nodes that may run a remote task.
#[derive(Debug)]
pub struct GetRemoteTaskTopologyCommand {
    remote_database: String,
    database_group_id: String,
    remote_task: String,
    tag: String,
    requested_node: Mutex<Option<ServerNode>>,
    result: Option<Vec<String>>,
}

impl GetRemoteTaskTopologyCommand {
    /// Port of `GetRemoteTaskTopologyCommand(remoteDatabase, databaseGroupId, remoteTask,
    /// tag)`.
    pub fn new(
        remote_database: impl Into<String>,
        database_group_id: impl Into<String>,
        remote_task: impl Into<String>,
        tag: impl Into<String>,
    ) -> Self {
        Self {
            remote_database: remote_database.into(),
            database_group_id: database_group_id.into(),
            remote_task: remote_task.into(),
            tag: tag.into(),
            requested_node: Mutex::new(None),
            result: None,
        }
    }

    /// Port of `RequestedNode`: the node the request was last sent to.
    pub fn requested_node(&self) -> Option<ServerNode> {
        self.requested_node
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Response {
    results: Option<Vec<serde_json::Value>>,
}

impl RavenCommand for GetRemoteTaskTopologyCommand {
    type Result = Vec<String>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = format!(
            "{}/info/remote-task/topology?database={}&remote-task={}&groupId={}&tag={}",
            node.url,
            escape_data_string(&self.remote_database),
            escape_data_string(&self.remote_task),
            escape_data_string(&self.database_group_id),
            escape_data_string(&self.tag)
        );
        *self
            .requested_node
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(node.clone());
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results = response
            .and_then(|r| serde_json::from_slice::<Response>(r).ok())
            .and_then(|r| r.results)
            .ok_or_else(Error::invalid_response)?;
        self.result = Some(
            results
                .into_iter()
                .map(|value| match value {
                    serde_json::Value::String(text) => text,
                    other => other.to_string(),
                })
                .collect(),
        );
        Ok(())
    }

    fn into_result(self) -> Vec<String> {
        take_result(self.result, "GetRemoteTaskTopologyCommand")
    }

    fn timeout(&self) -> Option<Duration> {
        Some(Duration::from_secs(15))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_response() {
        let node = ServerNode::new("http://a:8080", "db");
        let mut command = GetRemoteTaskTopologyCommand::new("db", "g/1", "task", "tag");
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://a:8080/info/remote-task/topology?database=db&remote-task=task&groupId=g%2F1&tag=tag"
        );
        assert!(command.requested_node().is_some());
        assert!(command.set_response(Some(b"{}"), false).is_err());
        command
            .set_response(Some(br#"{"Results":["http://a","http://b"]}"#), false)
            .unwrap();
        assert_eq!(command.into_result(), ["http://a", "http://b"]);
    }
}
