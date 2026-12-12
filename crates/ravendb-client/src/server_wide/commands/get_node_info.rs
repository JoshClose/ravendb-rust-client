//! Port of `Raven.Client/ServerWide/Commands/GetNodeInfoCommand.cs` (with `NodeInfo`).

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode, ServerNodeRole};
use crate::server_wide::RachisState;
use crate::server_wide::operations::BuildNumber;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `NodeInfo`: what `GET /cluster/node-info` says about a server.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct NodeInfo {
    /// The node's cluster tag (`?` before it joins a cluster).
    #[serde(default)]
    pub node_tag: Option<String>,
    /// The id of the cluster.
    #[serde(default)]
    pub topology_id: Option<String>,
    /// The server certificate, base64 encoded.
    #[serde(default)]
    pub certificate: Option<String>,
    /// The cluster status as the node sees it.
    #[serde(default)]
    pub cluster_status: Option<String>,
    /// Number of cores.
    #[serde(default)]
    pub number_of_cores: i32,
    /// Installed memory in GB.
    #[serde(default)]
    pub installed_memory_in_gb: f64,
    /// Memory the server may use, in GB.
    #[serde(default)]
    pub usable_memory_in_gb: f64,
    /// The server's build.
    #[serde(default)]
    pub build_info: Option<BuildNumber>,
    /// The operating system (`OsInfo`; typed in a later phase).
    #[serde(default)]
    pub os_info: Option<serde_json::Value>,
    /// The server's id.
    #[serde(default)]
    pub server_id: Option<uuid::Uuid>,
    /// The node's Raft state.
    #[serde(default)]
    pub current_state: Option<RachisState>,
    /// The node's role.
    #[serde(default)]
    pub server_role: ServerNodeRole,
    /// Whether the server listens on a fixed port.
    #[serde(default)]
    pub has_fixed_port: bool,
    /// The server's schema version.
    #[serde(default)]
    pub server_schema_version: i32,
}

/// `GET /cluster/node-info`.
#[derive(Debug, Clone, Default)]
pub struct GetNodeInfoCommand {
    timeout: Option<Duration>,
    result: Option<NodeInfo>,
}

impl GetNodeInfoCommand {
    /// A command with the default timeout.
    pub fn new() -> Self {
        Self::default()
    }

    /// A command with the given timeout.
    pub fn with_timeout(timeout: Duration) -> Self {
        Self {
            timeout: Some(timeout),
            result: None,
        }
    }
}

impl RavenCommand for GetNodeInfoCommand {
    type Result = NodeInfo;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!("{}/cluster/node-info", node.url)))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the node info", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> NodeInfo {
        take_result(self.result, "GetNodeInfoCommand")
    }

    fn timeout(&self) -> Option<Duration> {
        self.timeout
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_response() {
        let node = ServerNode::new("http://a:8080", "db");
        let command = GetNodeInfoCommand::with_timeout(Duration::from_secs(1));
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://a:8080/cluster/node-info"
        );
        assert_eq!(command.timeout(), Some(Duration::from_secs(1)));
        let mut command = GetNodeInfoCommand::new();
        command
            .set_response(
                Some(br#"{"NodeTag":"A","ServerRole":"Member","CurrentState":"Leader","NumberOfCores":8,"BuildInfo":{"ProductVersion":"6.2","BuildVersion":62024,"CommitHash":"abc","FullVersion":"6.2.24"},"ServerId":"8f8b9f4e-2a4b-4f5d-9d43-1c1f2a6b7c8d"}"#),
                false,
            )
            .unwrap();
        let info = command.into_result();
        assert_eq!(info.node_tag.as_deref(), Some("A"));
        assert_eq!(info.server_role, ServerNodeRole::Member);
        assert_eq!(info.current_state, Some(RachisState::Leader));
        assert_eq!(info.build_info.unwrap().build_version, 62024);
    }
}
