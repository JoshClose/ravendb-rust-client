//! Port of `Raven.Client/Documents/Operations/Operation.cs` and `OperationIdResult.cs`.
//!
//! **Stub:** the operations work (agent c) implements [`OperationHandle::wait_for_completion`]
//! (polling `GetOperationStateOperation`, as ADR-0007 decides until the Changes API in Phase
//! 6) and `kill`.

use crate::exceptions::{Error, Result};
use serde::Deserialize;

/// Port of `OperationIdResult`: what the server returns when it starts a long-running
/// operation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OperationIdResult {
    /// The operation's id.
    pub operation_id: i64,
    /// The node running the operation.
    #[serde(default)]
    pub operation_node_tag: Option<String>,
}

/// A long-running operation on the server (C#'s `Operation` class, renamed because
/// [`Operation`](crate::documents::operations::Operation) is the trait for `IOperation<T>`).
#[derive(Debug, Clone)]
pub struct OperationHandle {
    id: i64,
    node_tag: Option<String>,
}

impl OperationHandle {
    /// A handle for the operation with the given id, running on `node_tag`.
    pub fn new(id: i64, node_tag: Option<String>) -> Self {
        Self { id, node_tag }
    }

    /// Port of `Id`.
    pub fn id(&self) -> i64 {
        self.id
    }

    /// Port of `NodeTag`.
    pub fn node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }

    /// Port of `WaitForCompletionAsync`. Not implemented yet (operations work, agent c).
    pub async fn wait_for_completion(&self) -> Result<()> {
        Err(Error::not_supported(
            "OperationHandle::wait_for_completion is not implemented yet",
        ))
    }
}
