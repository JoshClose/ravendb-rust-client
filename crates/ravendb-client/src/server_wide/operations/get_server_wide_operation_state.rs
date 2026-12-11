//! Port of `Raven.Client/ServerWide/Operations/GetServerWideOperationStateOperation.cs`.

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::OperationState;
use crate::documents::operations::get_operation_state::read_state;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// Reads the state of a long-running server-wide operation (such as a compaction). The
/// result is `None` when the server doesn't know the operation.
#[derive(Debug, Clone, Copy)]
pub struct GetServerWideOperationStateOperation {
    id: i64,
}

impl GetServerWideOperationStateOperation {
    /// Port of `GetServerWideOperationStateOperation(id)`.
    pub fn new(id: i64) -> Self {
        Self { id }
    }
}

impl ServerOperation for GetServerWideOperationStateOperation {
    type Command = GetServerWideOperationStateCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetServerWideOperationStateCommand> {
        Ok(GetServerWideOperationStateCommand::new(self.id, None))
    }
}

/// `GET /operations/state?id=…` (C#'s internal `GetServerWideOperationStateCommand`).
#[derive(Debug, Clone)]
pub struct GetServerWideOperationStateCommand {
    id: i64,
    node_tag: Option<String>,
    result: Option<OperationState>,
}

impl GetServerWideOperationStateCommand {
    /// A command reading the state of server-wide operation `id`, on `node_tag` if given.
    pub fn new(id: i64, node_tag: Option<&str>) -> Self {
        Self {
            id,
            node_tag: node_tag.map(str::to_owned),
            result: None,
        }
    }
}

impl RavenCommand for GetServerWideOperationStateCommand {
    type Result = Option<OperationState>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/operations/state?id={}",
            node.url, self.id
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = read_state(response)?;
        Ok(())
    }

    fn into_result(self) -> Option<OperationState> {
        self.result
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let command = GetServerWideOperationStateOperation::new(5)
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
            .unwrap();
        assert_eq!(request.url, "http://127.0.0.1:8080/operations/state?id=5");
        assert!(command.is_read_request());
        assert_eq!(command.timeout(), None);
        assert_eq!(command.selected_node_tag(), None);
    }
}
