//! Port of `Raven.Client/Documents/Commands/KillOperationCommand.cs` and
//! `KillServerOperationCommand.cs` (internal in C#).

use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, ResponseType, ServerNode};

/// `POST /databases/{db}/operations/kill?id=…`: cancels a running operation.
#[derive(Debug, Clone)]
pub struct KillOperationCommand {
    id: i64,
    node_tag: Option<String>,
}

impl KillOperationCommand {
    /// Port of `KillOperationCommand(id)` and `KillOperationCommand(id, nodeTag)`: with a node
    /// tag, the request goes to that node (where the operation runs).
    pub fn new(id: i64, node_tag: Option<&str>) -> Self {
        Self {
            id,
            node_tag: node_tag.map(str::to_owned),
        }
    }
}

impl RavenCommand for KillOperationCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/operations/kill?id={}",
            node.url, node.database, self.id
        )))
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }

    fn into_result(self) {}
}

/// `POST /admin/operations/kill?id=…`: cancels a running server-wide operation (C#'s internal
/// `KillServerOperationCommand`).
#[derive(Debug, Clone)]
pub(crate) struct KillServerOperationCommand {
    id: i64,
    node_tag: Option<String>,
}

impl KillServerOperationCommand {
    pub(crate) fn new(id: i64, node_tag: Option<&str>) -> Self {
        Self {
            id,
            node_tag: node_tag.map(str::to_owned),
        }
    }
}

impl RavenCommand for KillServerOperationCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/admin/operations/kill?id={}",
            node.url, self.id
        )))
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_requests_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let command = KillOperationCommand::new(5, Some("A"));
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/operations/kill?id=5"
        );
        assert_eq!(command.selected_node_tag(), Some("A"));
        assert_eq!(command.response_type(), ResponseType::Empty);

        let command = KillServerOperationCommand::new(5, None);
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://127.0.0.1:8080/admin/operations/kill?id=5"
        );
        assert_eq!(command.selected_node_tag(), None);
    }
}
