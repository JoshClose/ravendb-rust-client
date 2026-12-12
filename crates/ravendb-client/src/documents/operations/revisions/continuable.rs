//! What `EnforceRevisionsConfigurationCommand` and `AdoptOrphanedRevisionsCommand` share: a
//! POST that starts a long-running operation and, when resuming, pins the node that ran the
//! previous run.

use super::RevisionsOperationContinuationParameters;
use crate::documents::operations::OperationIdResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenRequest, RequestBody, ServerNode};
use std::collections::BTreeMap;
use std::sync::OnceLock;

#[derive(Debug, Clone)]
pub(super) struct ContinuableCommand {
    path: &'static str,
    body: RequestBody,
    node_tags: BTreeMap<String, String>,
    /// C# assigns `SelectedNodeTag` inside `CreateRequest`, from the node's database; the
    /// executor reads it after building the request (to add `nodeTag`) and when it retries.
    /// A command always runs against one database, so the first value stays.
    selected_node_tag: OnceLock<Option<String>>,
    result: Option<OperationIdResult>,
}

impl ContinuableCommand {
    pub(super) fn new(
        path: &'static str,
        body: RequestBody,
        continuation: Option<&RevisionsOperationContinuationParameters>,
    ) -> Self {
        Self {
            path,
            body,
            node_tags: continuation
                .and_then(|c| c.node_tags.clone())
                .unwrap_or_default(),
            selected_node_tag: OnceLock::new(),
            result: None,
        }
    }

    pub(super) fn create_request(&self, node: &ServerNode) -> RavenRequest {
        self.selected_node_tag
            .get_or_init(|| self.node_tags.get(&node.database).cloned());
        RavenRequest::post(format!(
            "{}/databases/{}{}",
            node.url, node.database, self.path
        ))
        .with_body(self.body.clone())
    }

    pub(super) fn set_response(&mut self, response: Option<&[u8]>) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the operation id", e))?,
        );
        Ok(())
    }

    pub(super) fn into_result(self, command: &str) -> OperationIdResult {
        take_result(self.result, command)
    }

    pub(super) fn selected_node_tag(&self) -> Option<&str> {
        self.selected_node_tag.get()?.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pins_the_node_of_the_database_once_the_request_is_built() {
        let continuation = RevisionsOperationContinuationParameters::new()
            .node_tags(BTreeMap::from([("db".to_owned(), "C".to_owned())]));
        let mut command = ContinuableCommand::new(
            "/admin/x",
            RequestBody::json("{}").unwrap(),
            Some(&continuation),
        );
        assert_eq!(command.selected_node_tag(), None);
        let request = command.create_request(&ServerNode::new("http://a", "db"));
        assert_eq!(request.url, "http://a/databases/db/admin/x");
        assert_eq!(command.selected_node_tag(), Some("C"));
        assert_eq!(command.clone().selected_node_tag(), Some("C"));

        command
            .set_response(Some(br#"{"OperationId":7,"OperationNodeTag":"C"}"#))
            .unwrap();
        let result = command.into_result("X");
        assert_eq!(result.operation_id, 7);
        assert_eq!(result.operation_node_tag.as_deref(), Some("C"));

        let mut other = ContinuableCommand::new("/admin/x", RequestBody::json("{}").unwrap(), None);
        other.create_request(&ServerNode::new("http://a", "db"));
        assert_eq!(other.selected_node_tag(), None);
        assert!(other.set_response(None).is_err());
    }
}
