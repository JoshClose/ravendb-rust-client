//! Port of `Raven.Client/ServerWide/Commands/WaitForRaftIndexCommand.cs`.

use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};

/// Waits until a node has applied a Raft index (`GET /rachis/waitfor?index=…`), such as the
/// `raft_command_index` an operation returned.
#[derive(Debug, Clone)]
pub struct WaitForRaftIndexCommand {
    index: i64,
    node_tag: Option<String>,
}

impl WaitForRaftIndexCommand {
    /// Port of `WaitForRaftIndexCommand(index)`.
    pub fn new(index: i64) -> Self {
        Self {
            index,
            node_tag: None,
        }
    }

    /// Port of `WaitForRaftIndexCommand(index, nodeTag)`: wait on this node.
    pub fn on_node(index: i64, node_tag: impl Into<String>) -> Self {
        Self {
            index,
            node_tag: Some(node_tag.into()),
        }
    }
}

impl RavenCommand for WaitForRaftIndexCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        true
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/rachis/waitfor?index={}",
            node.url, self.index
        )))
    }

    fn into_result(self) {}

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}
