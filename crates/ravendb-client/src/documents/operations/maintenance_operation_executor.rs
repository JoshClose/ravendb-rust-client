//! Port of `Raven.Client/Documents/Operations/MaintenanceOperationExecutor.cs`.
//!
//! `ForNode` and `ForShard` are added by the operations work (agent c).

use super::{MaintenanceOperation, OperationHandle, OperationIdResult};
use crate::documents::DocumentStore;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RequestExecutor};
use crate::server_wide::operations::ServerOperationExecutor;
use std::sync::Arc;

/// Sends [`MaintenanceOperation`]s to a database, and gives access to server operations; get
/// one from [`DocumentStore::maintenance`](crate::DocumentStore::maintenance).
#[derive(Debug, Clone)]
pub struct MaintenanceOperationExecutor {
    store: DocumentStore,
    database_name: Option<String>,
}

impl MaintenanceOperationExecutor {
    pub(crate) fn new(store: DocumentStore, database_name: Option<String>) -> Self {
        let database_name = database_name.or_else(|| store.database().map(str::to_owned));
        Self {
            store,
            database_name: database_name.filter(|d| !d.trim().is_empty()),
        }
    }

    /// Port of `Server`: the executor for server-wide operations.
    pub fn server(&self) -> ServerOperationExecutor {
        ServerOperationExecutor::new(self.store.clone())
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
                "Cannot use Maintenance without a database defined, did you forget to call ForDatabase?",
            ));
        };
        self.store.request_executor(Some(database_name))
    }

    /// Port of `SendAsync`: runs the operation's command and returns its result.
    pub async fn send<O: MaintenanceOperation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        let executor = self.request_executor()?;
        let mut command = operation.get_command(executor.conventions())?;
        executor.execute(&mut command, None).await?;
        Ok(command.into_result())
    }

    /// Port of the `SendAsync` overload for operations returning `OperationIdResult`.
    pub async fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: MaintenanceOperation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let result = self.send(operation).await?;
        Ok(OperationHandle::new(
            result.operation_id,
            result.operation_node_tag,
        ))
    }
}
