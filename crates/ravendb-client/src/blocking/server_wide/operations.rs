//! The blocking form of [`crate::server_wide::operations`]: [`ServerOperationExecutor`]. The
//! server operations themselves are the async API's.

use crate::blocking::documents::operations::OperationHandle;
use crate::blocking::runtime::Runtime;
use crate::documents::operations::OperationIdResult;
use crate::exceptions::Result;
use crate::http::RavenCommand;
use crate::server_wide::operations::{
    ServerOperation, ServerOperationExecutor as AsyncServerOperationExecutor,
};

/// The blocking form of [`crate::server_wide::operations::ServerOperationExecutor`]: sends
/// operations to the server or cluster; from
/// [`MaintenanceOperationExecutor::server`](crate::blocking::documents::operations::MaintenanceOperationExecutor::server).
#[derive(Debug, Clone)]
pub struct ServerOperationExecutor {
    inner: AsyncServerOperationExecutor,
    runtime: Runtime,
}

impl ServerOperationExecutor {
    pub(crate) fn new(inner: AsyncServerOperationExecutor, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// Same as [`for_node`](AsyncServerOperationExecutor::for_node) in the async API: an
    /// executor that sends to the node with this tag only.
    pub fn for_node(&self, node_tag: &str) -> Result<Self> {
        let inner = self.runtime.block_on(self.inner.for_node(node_tag))?;
        Ok(Self::new(inner, self.runtime.clone()))
    }

    /// Same as [`node_tag`](AsyncServerOperationExecutor::node_tag) in the async API.
    pub fn node_tag(&self) -> Option<&str> {
        self.inner.node_tag()
    }

    /// Same as [`send`](AsyncServerOperationExecutor::send) in the async API.
    pub fn send<O: ServerOperation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        self.runtime.block_on(self.inner.send(operation))
    }

    /// Same as [`start`](AsyncServerOperationExecutor::start) in the async API.
    pub fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: ServerOperation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let handle = self.runtime.block_on(self.inner.start(operation))?;
        Ok(OperationHandle::new(handle, self.runtime.clone()))
    }
}
