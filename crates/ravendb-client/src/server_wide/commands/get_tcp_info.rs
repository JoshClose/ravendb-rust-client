//! Port of `Raven.Client/ServerWide/Commands/GetTcpInfoCommand.cs` (with
//! `TcpConnectionInfo.cs`).
//!
//! The internal constructors used by replication (`dbId`, `etag`, `senderUrl`) are added with
//! the features that need them. `RequestedNode` is not kept: `create_request` can't record
//! state, and the caller knows the node it executed the command on.

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::url_encode;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `TcpConnectionInfo`: where a server listens for RavenDB's TCP protocol.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TcpConnectionInfo {
    /// The TCP port (obsolete in C#: servers send `url` instead and leave this 0).
    #[serde(default)]
    pub port: i32,
    /// The TCP URL, such as `tcp://127.0.0.1:38888`.
    #[serde(default)]
    pub url: Option<String>,
    /// The server certificate, base64 encoded (secured servers).
    #[serde(default)]
    pub certificate: Option<String>,
    /// All URLs the server listens on.
    #[serde(default)]
    pub urls: Option<Vec<String>>,
    /// The node's cluster tag.
    #[serde(default)]
    pub node_tag: Option<String>,
    /// The server's id.
    #[serde(default)]
    pub server_id: Option<String>,
}

/// `GET /info/tcp?tag={tag}` (or `/databases/{db}/info/tcp`), with a 15 second timeout. The
/// cluster request executor uses it as its health check, with the tag `health-check`.
#[derive(Debug, Clone)]
pub struct GetTcpInfoCommand {
    tag: String,
    database_name: Option<String>,
    result: Option<TcpConnectionInfo>,
}

impl GetTcpInfoCommand {
    /// Port of `GetTcpInfoCommand(tag)`: asks the server; `tag` identifies the caller in the
    /// server's logs.
    pub fn new(tag: impl Into<String>) -> Self {
        Self {
            tag: tag.into(),
            database_name: None,
            result: None,
        }
    }

    /// Port of `GetTcpInfoCommand(tag, dbName)`: asks about a database.
    pub fn for_database(tag: impl Into<String>, database_name: impl Into<String>) -> Self {
        Self {
            database_name: Some(database_name.into()).filter(|d| !d.is_empty()),
            ..Self::new(tag)
        }
    }
}

impl RavenCommand for GetTcpInfoCommand {
    type Result = TcpConnectionInfo;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // C# interpolates the tag as is; it is always a plain word.
        let url = match &self.database_name {
            None => format!("{}/info/tcp?tag={}", node.url, url_encode(&self.tag)),
            Some(database) => format!(
                "{}/databases/{database}/info/tcp?tag={}",
                node.url,
                url_encode(&self.tag)
            ),
        };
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
        take_result(self.result, "GetTcpInfoCommand")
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
        let node = ServerNode::new("http://a:8080", "");
        let mut command = GetTcpInfoCommand::new("health-check");
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://a:8080/info/tcp?tag=health-check"
        );
        assert_eq!(command.timeout(), Some(Duration::from_secs(15)));
        assert!(command.is_read_request());
        assert_eq!(
            GetTcpInfoCommand::for_database("x", "db")
                .create_request(&node)
                .unwrap()
                .url,
            "http://a:8080/databases/db/info/tcp?tag=x"
        );
        command
            .set_response(
                Some(br#"{"Port":38888,"Url":"tcp://127.0.0.1:38888","Certificate":null,"Urls":["tcp://127.0.0.1:38888"],"NodeTag":"A","ServerId":"x"}"#),
                false,
            )
            .unwrap();
        let info = command.into_result();
        assert_eq!(info.port, 38888);
        assert_eq!(info.node_tag.as_deref(), Some("A"));
        assert!(matches!(
            GetTcpInfoCommand::new("t").set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
    }
}
