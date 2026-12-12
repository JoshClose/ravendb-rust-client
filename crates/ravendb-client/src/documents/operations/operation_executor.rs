//! Port of `Raven.Client/Documents/Operations/OperationExecutor.cs` and
//! `OperationExecutor.Operations.cs`. The patch helpers of `OperationExecutor.Patching.cs`
//! arrive with `PatchOperation` (Phase 3).

use super::{Operation, OperationHandle, OperationIdResult};
use crate::documents::DocumentStore;
use crate::documents::session::SessionInfo;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RequestExecutor};
use std::sync::Arc;

/// Sends [`Operation`]s to a database; get one from
/// [`DocumentStore::operations`](crate::DocumentStore::operations).
#[derive(Debug, Clone)]
pub struct OperationExecutor {
    store: DocumentStore,
    database_name: Option<String>,
}

impl OperationExecutor {
    pub(crate) fn new(store: DocumentStore, database_name: Option<String>) -> Self {
        let database_name = database_name.or_else(|| store.database().map(str::to_owned));
        Self {
            store,
            database_name: database_name.filter(|d| !d.trim().is_empty()),
        }
    }

    /// Port of `ForDatabase`: the same executor for another database.
    pub fn for_database(&self, database_name: &str) -> Self {
        if self
            .database_name
            .as_deref()
            .is_some_and(|d| d.eq_ignore_ascii_case(database_name))
        {
            return self.clone();
        }
        Self::new(self.store.clone(), Some(database_name.to_owned()))
    }

    fn request_executor(&self) -> Result<Arc<RequestExecutor>> {
        let Some(database_name) = &self.database_name else {
            return Err(Error::invalid_operation(
                "Cannot use Operations without a database defined, did you forget to call ForDatabase?",
            ));
        };
        self.store.request_executor(Some(database_name))
    }

    async fn execute<O: Operation>(
        &self,
        executor: &RequestExecutor,
        operation: O,
        session_info: Option<&SessionInfo>,
    ) -> Result<O::Command> {
        let mut command =
            operation.get_command(&self.store, executor.conventions(), executor.cache())?;
        executor.execute(&mut command, session_info).await?;
        Ok(command)
    }

    /// Port of `SendAsync`: runs the operation's command and returns its result.
    pub async fn send<O: Operation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        self.send_with_session_info(operation, None).await
    }

    /// Port of `SendAsync(operation, sessionInfo)`.
    pub async fn send_with_session_info<O: Operation>(
        &self,
        operation: O,
        session_info: Option<&SessionInfo>,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        let executor = self.request_executor()?;
        Ok(self
            .execute(&executor, operation, session_info)
            .await?
            .into_result())
    }

    /// Port of the `SendAsync` overload for operations returning `OperationIdResult`: starts
    /// the operation and returns a handle to wait for it.
    pub async fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: Operation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        self.start_with_session_info(operation, None).await
    }

    /// Port of `SendAsync(IOperation<OperationIdResult>, sessionInfo)`.
    pub async fn start_with_session_info<O>(
        &self,
        operation: O,
        session_info: Option<&SessionInfo>,
    ) -> Result<OperationHandle>
    where
        O: Operation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let executor = self.request_executor()?;
        let command = self.execute(&executor, operation, session_info).await?;
        let selected = command.selected_node_tag().map(str::to_owned);
        let result = command.into_result();
        // C#: command.SelectedNodeTag ?? command.Result.OperationNodeTag.
        let node = selected.or(result.operation_node_tag);
        Ok(OperationHandle::new(executor, result.operation_id, node))
    }
}
