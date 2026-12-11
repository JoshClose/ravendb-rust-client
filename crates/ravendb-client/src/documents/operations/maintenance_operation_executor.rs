//! Port of `Raven.Client/Documents/Operations/MaintenanceOperationExecutor.cs`.
//!
//! `ForShard` arrives with sharding support.

use super::{MaintenanceOperation, OperationHandle, OperationIdResult};
use crate::documents::DocumentStore;
use crate::exceptions::{Error, Result};
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, RequestExecutor, ResponseDisposeHandling,
    ResponseType, ServerNode,
};
use crate::server_wide::operations::ServerOperationExecutor;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

/// Sends [`MaintenanceOperation`]s to a database, and gives access to server operations; get
/// one from [`DocumentStore::maintenance`](crate::DocumentStore::maintenance).
#[derive(Debug, Clone)]
pub struct MaintenanceOperationExecutor {
    store: DocumentStore,
    database_name: Option<String>,
    node_tag: Option<String>,
}

impl MaintenanceOperationExecutor {
    pub(crate) fn new(
        store: DocumentStore,
        database_name: Option<String>,
        node_tag: Option<String>,
    ) -> Self {
        let database_name = database_name.or_else(|| store.database().map(str::to_owned));
        Self {
            store,
            database_name: database_name.filter(|d| !d.trim().is_empty()),
            node_tag,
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
        Self::new(
            self.store.clone(),
            Some(database_name.to_owned()),
            self.node_tag.clone(),
        )
    }

    /// Port of `ForNode`: the same executor, sending every operation to the node with the
    /// given tag (no failover).
    pub fn for_node(&self, node_tag: &str) -> Self {
        if self
            .node_tag
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case(node_tag))
        {
            return self.clone();
        }
        Self::new(
            self.store.clone(),
            self.database_name.clone(),
            Some(node_tag.to_owned()),
        )
    }

    fn request_executor(&self) -> Result<Arc<RequestExecutor>> {
        let Some(database_name) = &self.database_name else {
            return Err(Error::invalid_operation(
                "Cannot use Maintenance without a database defined, did you forget to call ForDatabase?",
            ));
        };
        self.store.request_executor(Some(database_name))
    }

    async fn execute<O: MaintenanceOperation>(
        &self,
        executor: &RequestExecutor,
        operation: O,
    ) -> Result<OnNode<O::Command>> {
        let command = operation.get_command(executor.conventions())?;
        // Port of ApplyNodeTagAndShardNumberToCommandIfSet.
        let mut command = OnNode::new(command, self.node_tag.clone());
        executor.execute(&mut command, None).await?;
        Ok(command)
    }

    /// Port of `SendAsync`: runs the operation's command and returns its result.
    pub async fn send<O: MaintenanceOperation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        let executor = self.request_executor()?;
        Ok(self.execute(&executor, operation).await?.into_result())
    }

    /// Port of the `SendAsync` overload for operations returning `OperationIdResult`: starts
    /// the operation and returns a handle to wait for it.
    pub async fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: MaintenanceOperation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let executor = self.request_executor()?;
        let command = self.execute(&executor, operation).await?;
        let selected = command.selected_node_tag().map(str::to_owned);
        let result = command.into_result();
        // C#: command.SelectedNodeTag ?? command.Result.OperationNodeTag.
        let node = selected.or(result.operation_node_tag);
        Ok(OperationHandle::new(executor, result.operation_id, node))
    }
}

/// A command sent to a given node (C#'s `command.SelectedNodeTag = _nodeTag`): everything is
/// delegated to the wrapped command except the selected node.
#[derive(Debug, Clone)]
pub(crate) struct OnNode<C> {
    inner: C,
    node_tag: Option<String>,
}

impl<C> OnNode<C> {
    pub(crate) fn new(inner: C, node_tag: Option<String>) -> Self {
        Self { inner, node_tag }
    }
}

impl<C: RavenCommand> RavenCommand for OnNode<C> {
    type Result = C::Result;

    fn is_read_request(&self) -> bool {
        self.inner.is_read_request()
    }

    fn response_type(&self) -> ResponseType {
        self.inner.response_type()
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        self.inner.create_request(node)
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        self.inner.set_response(response, from_cache)
    }

    fn set_response_raw(
        &mut self,
        response: Option<RavenResponse>,
    ) -> impl Future<Output = Result<()>> + Send {
        self.inner.set_response_raw(response)
    }

    fn process_response(
        &mut self,
        cache: &HttpCache,
        response: RavenResponse,
        url: &str,
    ) -> impl Future<Output = Result<ResponseDisposeHandling>> + Send {
        self.inner.process_response(cache, response, url)
    }

    fn into_result(self) -> C::Result {
        self.inner.into_result()
    }

    fn timeout(&self) -> Option<Duration> {
        self.inner.timeout()
    }

    fn can_cache(&self) -> bool {
        self.inner.can_cache()
    }

    fn can_cache_aggressively(&self) -> bool {
        self.inner.can_cache_aggressively()
    }

    fn can_read_from_cache(&self) -> bool {
        self.inner.can_read_from_cache()
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag
            .as_deref()
            .or_else(|| self.inner.selected_node_tag())
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        self.inner.raft_unique_request_id()
    }

    fn on_response_failure(&mut self, response_status: http::StatusCode) -> Result<()> {
        self.inner.on_response_failure(response_status)
    }

    fn prepare_to_broadcast(&self) -> Option<Self> {
        self.inner.prepare_to_broadcast().map(|inner| Self {
            inner,
            node_tag: self.node_tag.clone(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::commands::{KillOperationCommand, NextIdentityForCommand};

    #[test]
    fn the_node_tag_overrides_the_commands() {
        let command = OnNode::new(
            KillOperationCommand::new(1, Some("B")),
            Some("A".to_owned()),
        );
        assert_eq!(command.selected_node_tag(), Some("A"));
        assert_eq!(command.response_type(), ResponseType::Empty);
        let command = OnNode::new(KillOperationCommand::new(1, Some("B")), None);
        assert_eq!(command.selected_node_tag(), Some("B"));
        let command = OnNode::new(NextIdentityForCommand::new("users"), Some("A".to_owned()));
        let copy = command.prepare_to_broadcast().unwrap();
        assert_eq!(copy.selected_node_tag(), Some("A"));
        assert_eq!(
            copy.raft_unique_request_id(),
            command.raft_unique_request_id()
        );
    }

    #[test]
    fn for_node_and_for_database_keep_each_other() {
        let store = DocumentStore::builder()
            .urls(["http://localhost:8080"])
            .database("db")
            .initialize()
            .unwrap();
        let executor = store.maintenance().for_node("A").for_database("other");
        assert_eq!(executor.node_tag.as_deref(), Some("A"));
        assert_eq!(executor.database_name.as_deref(), Some("other"));
        let same = executor.for_node("a");
        assert_eq!(same.node_tag.as_deref(), Some("A"));
    }
}
