//! Port of `Raven.Client/ServerWide/Operations/ServerOperationExecutor.cs`.
//!
//! `ForNode` is added by the server operations work (agent c).

use super::ServerOperation;
use crate::documents::DocumentStore;
use crate::documents::operations::{OperationHandle, OperationIdResult};
use crate::exceptions::Result;
use crate::http::RavenCommand;

/// Sends [`ServerOperation`]s through the store's cluster request executor; get one from
/// `store.maintenance().server()`.
#[derive(Debug, Clone)]
pub struct ServerOperationExecutor {
    store: DocumentStore,
}

impl ServerOperationExecutor {
    pub(crate) fn new(store: DocumentStore) -> Self {
        Self { store }
    }

    /// Port of `SendAsync`: runs the operation's command and returns its result.
    pub async fn send<O: ServerOperation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        let executor = self.store.cluster_request_executor()?;
        let mut command = operation.get_command(executor.conventions())?;
        executor.execute(&mut command, None).await?;
        Ok(command.into_result())
    }

    /// Port of the `SendAsync` overload for operations returning `OperationIdResult`.
    pub async fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: ServerOperation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let result = self.send(operation).await?;
        Ok(OperationHandle::new(
            result.operation_id,
            result.operation_node_tag,
        ))
    }
}
