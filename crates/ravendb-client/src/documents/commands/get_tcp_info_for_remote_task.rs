//! Port of `Raven.Client/Documents/Commands/GetTcpInfoForRemoteTaskCommand.cs` (internal in
//! C#).

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::server_wide::commands::TcpConnectionInfo;
use crate::util::escape_data_string;
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// `GET /info/remote-task/tcp?database=…&remote-task=…&tag=…[&verify-database=true]`, with
/// a 15 second timeout: where to open a TCP connection for a task, such as a subscription.
#[derive(Debug)]
pub struct GetTcpInfoForRemoteTaskCommand {
    remote_database: String,
    remote_task: String,
    tag: String,
    verify_database: bool,
    requested_node: Mutex<Option<ServerNode>>,
    result: Option<TcpConnectionInfo>,
}

impl GetTcpInfoForRemoteTaskCommand {
    /// Port of `GetTcpInfoForRemoteTaskCommand(tag, remoteDatabase, remoteTask,
    /// verifyDatabase)`.
    pub fn new(
        tag: impl Into<String>,
        remote_database: impl Into<String>,
        remote_task: impl Into<String>,
        verify_database: bool,
    ) -> Self {
        Self {
            remote_database: remote_database.into(),
            remote_task: remote_task.into(),
            tag: tag.into(),
            verify_database,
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

    /// The result, without consuming the command (so [`requested_node`](Self::requested_node)
    /// stays readable).
    pub fn result(&self) -> Option<&TcpConnectionInfo> {
        self.result.as_ref()
    }
}

impl RavenCommand for GetTcpInfoForRemoteTaskCommand {
    type Result = TcpConnectionInfo;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/info/remote-task/tcp?database={}&remote-task={}&tag={}",
            node.url,
            escape_data_string(&self.remote_database),
            escape_data_string(&self.remote_task),
            escape_data_string(&self.tag)
        );
        if self.verify_database {
            url.push_str("&verify-database=true");
        }
        *self
            .requested_node
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(node.clone());
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the TCP connection info", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> TcpConnectionInfo {
        take_result(self.result, "GetTcpInfoForRemoteTaskCommand")
    }

    fn timeout(&self) -> Option<Duration> {
        Some(Duration::from_secs(15))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_records_the_node() {
        let node = ServerNode::new("http://a:8080", "db");
        let command = GetTcpInfoForRemoteTaskCommand::new("Subscription/db", "db", "my sub", true);
        assert_eq!(command.requested_node(), None);
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://a:8080/info/remote-task/tcp?database=db&remote-task=my%20sub&tag=Subscription%2Fdb&verify-database=true"
        );
        assert_eq!(command.requested_node().unwrap().url, "http://a:8080");
        assert_eq!(command.timeout(), Some(Duration::from_secs(15)));
        let plain = GetTcpInfoForRemoteTaskCommand::new("t", "db", "s", false);
        assert!(!plain.create_request(&node).unwrap().url.contains("verify"));
    }
}
