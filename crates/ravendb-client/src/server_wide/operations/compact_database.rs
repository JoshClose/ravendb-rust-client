//! Port of `Raven.Client/ServerWide/Operations/CompactDatabaseOperation.cs`.
//!
//! The finished operation's result arrives as
//! [`OperationResult::Other`](crate::documents::operations::OperationResult::Other); read it
//! with [`CompactionResult::from_operation_result`](super::CompactionResult::from_operation_result).

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::OperationIdResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::CompactSettings;

/// Compacts a database's storage, as a long-running server operation: send it with
/// [`ServerOperationExecutor::start`](super::ServerOperationExecutor::start).
#[derive(Debug, Clone)]
pub struct CompactDatabaseOperation {
    settings: CompactSettings,
    node_tag: Option<String>,
}

impl CompactDatabaseOperation {
    /// Port of `CompactDatabaseOperation(CompactSettings)`.
    pub fn new(settings: CompactSettings) -> Self {
        Self {
            settings,
            node_tag: None,
        }
    }

    /// Port of the internal `CompactDatabaseOperation(CompactSettings, nodeTag)`: compacts
    /// the database on the given node.
    #[must_use]
    pub fn on_node(mut self, node_tag: impl Into<String>) -> Self {
        self.node_tag = Some(node_tag.into());
        self
    }
}

impl ServerOperation for CompactDatabaseOperation {
    type Command = CompactDatabaseCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<CompactDatabaseCommand> {
        Ok(CompactDatabaseCommand {
            body: RequestBody::json(&self.settings)?,
            node_tag: self.node_tag.clone(),
            result: None,
        })
    }
}

/// `POST /admin/compact` (C#'s private `CompactDatabaseOperation.CompactDatabaseCommand`).
#[derive(Debug, Clone)]
pub struct CompactDatabaseCommand {
    body: RequestBody,
    node_tag: Option<String>,
    result: Option<OperationIdResult>,
}

impl RavenCommand for CompactDatabaseCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!("{}/admin/compact", node.url)).with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the operation id", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "CompactDatabaseCommand")
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}
