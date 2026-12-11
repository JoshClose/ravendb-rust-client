//! Port of `Raven.Client/ServerWide/Operations/ServerOperationExecutor.cs`.

use super::{GetBuildNumberOperation, ServerOperation};
use crate::documents::DocumentStore;
use crate::documents::operations::{OperationHandle, OperationIdResult};
use crate::exceptions::{Error, Result};
use crate::http::{ClusterRequestExecutor, RavenCommand, Topology};
use std::sync::Arc;

/// Sends [`ServerOperation`]s through the store's cluster request executor; get one from
/// `store.maintenance().server()`.
#[derive(Debug, Clone)]
pub struct ServerOperationExecutor {
    store: DocumentStore,
    node_tag: Option<String>,
    /// The single-node executor of a [`for_node`](Self::for_node) executor.
    node_executor: Option<ClusterRequestExecutor>,
}

impl ServerOperationExecutor {
    pub(crate) fn new(store: DocumentStore) -> Self {
        Self {
            store,
            node_tag: None,
            node_executor: None,
        }
    }

    fn request_executor(&self) -> Result<ClusterRequestExecutor> {
        match &self.node_executor {
            Some(executor) => Ok(executor.clone()),
            None => self.store.cluster_request_executor(),
        }
    }

    /// Port of `ForNode`: an executor sending server operations to the node with the given
    /// tag only. Its request executor is created once per node and store, and closed with the
    /// store.
    ///
    /// Fails if the conventions disable topology updates, or if the node isn't in the cluster
    /// topology (which is fetched first if it isn't known yet).
    pub async fn for_node(&self, node_tag: &str) -> Result<Self> {
        if node_tag.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'nodeTag')",
            ));
        }
        if self
            .node_tag
            .as_deref()
            .is_some_and(|t| t.eq_ignore_ascii_case(node_tag))
        {
            return Ok(self.clone());
        }
        if self.store.conventions().disable_topology_updates() {
            return Err(Error::invalid_operation(
                "Cannot switch server operation executor, because Conventions.DisableTopologyUpdates is set to 'true'.",
            ));
        }
        if let Some((tag, executor)) = self.store.server_executor_for_node(node_tag) {
            return Ok(Self {
                store: self.store.clone(),
                node_tag: Some(tag),
                node_executor: Some(executor),
            });
        }
        // C# uses the initial executor (the store's) to find the node.
        let initial = self.store.cluster_request_executor()?;
        let topology = topology(&initial).await?;
        let Some(node) = topology.nodes.iter().find(|n| {
            n.cluster_tag
                .as_deref()
                .is_some_and(|t| t.eq_ignore_ascii_case(node_tag))
        }) else {
            let available: Vec<&str> = topology
                .nodes
                .iter()
                .map(|n| n.cluster_tag.as_deref().unwrap_or_default())
                .collect();
            return Err(Error::invalid_operation(format!(
                "Could not find node '{node_tag}' in the topology. Available nodes: [{}]",
                available.join(", ")
            )));
        };
        let tag = node
            .cluster_tag
            .clone()
            .unwrap_or_else(|| node_tag.to_owned());
        let executor = ClusterRequestExecutor::create_for_single_node(
            &node.url,
            self.store.certificate().cloned(),
            self.store.conventions().clone(),
        )?;
        let executor = self.store.add_server_executor_for_node(&tag, executor)?;
        Ok(Self {
            store: self.store.clone(),
            node_tag: Some(tag),
            node_executor: Some(executor),
        })
    }

    /// The node this executor sends operations to, if it was made with
    /// [`for_node`](Self::for_node).
    pub fn node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }

    /// Port of `SendAsync`: runs the operation's command and returns its result.
    pub async fn send<O: ServerOperation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        let executor = self.request_executor()?;
        let mut command = operation.get_command(executor.conventions())?;
        executor.execute(&mut command, None).await?;
        Ok(command.into_result())
    }

    /// Port of the `SendAsync` overload for operations returning `OperationIdResult`: starts
    /// the operation and returns a handle (C#'s `ServerWideOperation`) to wait for it.
    pub async fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: ServerOperation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let executor = self.request_executor()?;
        let mut command = operation.get_command(executor.conventions())?;
        executor.execute(&mut command, None).await?;
        let selected = command.selected_node_tag().map(str::to_owned);
        let result = command.into_result();
        // C#: command.SelectedNodeTag ?? command.Result.OperationNodeTag.
        let node = selected.or(result.operation_node_tag);
        Ok(OperationHandle::server_wide(
            executor.executor().clone(),
            result.operation_id,
            node,
        ))
    }
}

/// Port of `GetTopology`: the cluster topology, refreshed with a cheap request if the first
/// topology update hasn't happened (or failed).
async fn topology(executor: &ClusterRequestExecutor) -> Result<Arc<Topology>> {
    if let Some(topology) = executor.topology().filter(|t| !t.nodes.is_empty()) {
        return Ok(topology);
    }
    if let Ok(mut command) = GetBuildNumberOperation::new().get_command(executor.conventions()) {
        // Errors are ignored, as in C#: only the topology matters.
        let _ = executor.execute(&mut command, None).await;
    }
    executor
        .topology()
        .filter(|t| !t.nodes.is_empty())
        .ok_or_else(|| Error::invalid_operation("Could not fetch the topology."))
}
