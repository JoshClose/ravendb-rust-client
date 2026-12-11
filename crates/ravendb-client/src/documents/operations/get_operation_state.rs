//! Port of `Raven.Client/Documents/Operations/GetOperationStateOperation.cs`.

use super::{MaintenanceOperation, OperationState};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use std::time::Duration;

/// Reads the state of a long-running operation of a database. The result is `None` when
/// the server doesn't know the operation (yet, or anymore).
#[derive(Debug, Clone)]
pub struct GetOperationStateOperation {
    id: i64,
    node_tag: Option<String>,
}

impl GetOperationStateOperation {
    /// Port of `GetOperationStateOperation(id)` and `GetOperationStateOperation(id,
    /// nodeTag)`: with a node tag, the state is read from that node (where the operation
    /// runs).
    pub fn new(id: i64, node_tag: Option<&str>) -> Self {
        Self {
            id,
            node_tag: node_tag.map(str::to_owned),
        }
    }
}

impl MaintenanceOperation for GetOperationStateOperation {
    type Command = GetOperationStateCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<GetOperationStateCommand> {
        Ok(GetOperationStateCommand::new(
            self.id,
            self.node_tag.as_deref(),
        ))
    }
}

/// `GET /databases/{db}/operations/state?id=…` (C#'s internal
/// `GetOperationStateOperation.GetOperationStateCommand`), with a 15-second timeout.
#[derive(Debug, Clone)]
pub struct GetOperationStateCommand {
    id: i64,
    node_tag: Option<String>,
    result: Option<OperationState>,
}

impl GetOperationStateCommand {
    /// A command reading the state of operation `id`, on `node_tag` if given.
    pub fn new(id: i64, node_tag: Option<&str>) -> Self {
        Self {
            id,
            node_tag: node_tag.map(str::to_owned),
            result: None,
        }
    }
}

/// Parses an operation state; a missing body leaves the result `None`, as in C#.
pub(crate) fn read_state(response: Option<&[u8]>) -> Result<Option<OperationState>> {
    response
        .map(|body| {
            serde_json::from_slice(body)
                .map_err(|e| Error::deserialization("the operation state", e))
        })
        .transpose()
}

impl RavenCommand for GetOperationStateCommand {
    type Result = Option<OperationState>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/operations/state?id={}",
            node.url, node.database, self.id
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = read_state(response)?;
        Ok(())
    }

    fn into_result(self) -> Option<OperationState> {
        self.result
    }

    fn timeout(&self) -> Option<Duration> {
        Some(Duration::from_secs(15))
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::OperationStatus;

    #[test]
    fn builds_the_request_like_csharp() {
        let mut command = GetOperationStateOperation::new(5, Some("A"))
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/operations/state?id=5"
        );
        assert!(command.is_read_request());
        assert_eq!(command.timeout(), Some(Duration::from_secs(15)));
        assert_eq!(command.selected_node_tag(), Some("A"));
        command
            .set_response(
                Some(br#"{"Status":"Canceled","Result":null,"Progress":null}"#),
                false,
            )
            .unwrap();
        assert_eq!(
            command.into_result().map(|s| s.status),
            Some(OperationStatus::Canceled)
        );
        let mut command = GetOperationStateCommand::new(5, None);
        command.set_response(None, false).unwrap();
        assert_eq!(command.into_result(), None);
    }
}
