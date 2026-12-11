//! Port of `Raven.Client/Documents/Commands/GetNextOperationIdCommand.cs`.

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::Deserialize;

/// `GET /databases/{db}/operations/next-operation-id`: reserves an id for an operation the
/// client starts itself (bulk insert, smuggler). Read [`node_tag`](Self::node_tag) before
/// taking the id with `into_result`.
#[derive(Debug, Clone, Default)]
pub struct GetNextOperationIdCommand {
    node_tag: Option<String>,
    result: Option<i64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NextOperationId {
    #[serde(default)]
    id: i64,
    #[serde(default)]
    node_tag: Option<String>,
}

impl GetNextOperationIdCommand {
    /// A command reserving the next operation id.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `NodeTag`: the node that reserved the id.
    pub fn node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

impl RavenCommand for GetNextOperationIdCommand {
    type Result = i64;

    // Disables caching.
    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/operations/next-operation-id",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let parsed: NextOperationId = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the next operation id", e))?;
        self.node_tag = parsed.node_tag;
        self.result = Some(parsed.id);
        Ok(())
    }

    fn into_result(self) -> i64 {
        take_result(self.result, "GetNextOperationIdCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_id() {
        let mut command = GetNextOperationIdCommand::new();
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/operations/next-operation-id"
        );
        assert!(!command.is_read_request());
        command
            .set_response(Some(br#"{"Id":7,"NodeTag":"A"}"#), false)
            .unwrap();
        assert_eq!(command.node_tag(), Some("A"));
        assert_eq!(command.into_result(), 7);
    }
}
