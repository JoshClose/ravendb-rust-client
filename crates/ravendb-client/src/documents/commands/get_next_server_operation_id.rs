//! Port of `Raven.Client/Documents/Commands/GetNextServerOperationIdCommand.cs` (internal in
//! C#).

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::Deserialize;

/// `GET /admin/operations/next-operation-id`: reserves an id for a server-wide operation the
/// client starts itself. Read [`node_tag`](Self::node_tag) before taking the id with
/// `into_result`.
#[derive(Debug, Clone, Default)]
pub struct GetNextServerOperationIdCommand {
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

impl GetNextServerOperationIdCommand {
    /// A command reserving the next server operation id.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `NodeTag`: the node that reserved the id.
    pub fn node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

impl RavenCommand for GetNextServerOperationIdCommand {
    type Result = i64;

    // Disables caching.
    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/admin/operations/next-operation-id",
            node.url
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let parsed: NextOperationId = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the next server operation id", e))?;
        self.node_tag = parsed.node_tag;
        self.result = Some(parsed.id);
        Ok(())
    }

    fn into_result(self) -> i64 {
        take_result(self.result, "GetNextServerOperationIdCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_id_and_node() {
        let mut command = GetNextServerOperationIdCommand::new();
        command
            .set_response(Some(br#"{"Id":12,"NodeTag":"A"}"#), false)
            .unwrap();
        assert_eq!(command.node_tag(), Some("A"));
        assert_eq!(command.into_result(), 12);
    }
}
