//! The blocking forms of [`crate::documents::operations`]: the operation executors and
//! [`OperationHandle`]. The operations themselves are the async API's.

pub mod attachments;

use crate::blocking::runtime::Runtime;
use crate::blocking::server_wide::operations::ServerOperationExecutor;
use crate::documents::operations::{
    MaintenanceOperation, MaintenanceOperationExecutor as AsyncMaintenanceOperationExecutor,
    Operation, OperationExecutor as AsyncOperationExecutor,
    OperationHandle as AsyncOperationHandle, OperationIdResult, OperationProgress, OperationResult,
    PatchOperation, PatchOperationResult, PatchStatus,
};
use crate::documents::session::SessionInfo;
use crate::exceptions::Result;
use crate::http::RavenCommand;
use serde::de::DeserializeOwned;
use std::time::Duration;

/// The blocking form of [`crate::documents::operations::OperationExecutor`]: sends
/// [`Operation`]s to a database; from
/// [`DocumentStore::operations`](crate::blocking::DocumentStore::operations).
#[derive(Debug, Clone)]
pub struct OperationExecutor {
    inner: AsyncOperationExecutor,
    runtime: Runtime,
}

impl OperationExecutor {
    pub(crate) fn new(inner: AsyncOperationExecutor, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// Same as [`for_database`](AsyncOperationExecutor::for_database) in the async API.
    pub fn for_database(&self, database_name: &str) -> Self {
        Self::new(self.inner.for_database(database_name), self.runtime.clone())
    }

    /// Same as [`send`](AsyncOperationExecutor::send) in the async API: runs the operation's
    /// command and returns its result.
    ///
    /// Results that hold a stream of the async API (an attachment's content) are read with
    /// [`DocumentStore::block_on`](crate::blocking::DocumentStore::block_on), or through the
    /// session's [attachments](crate::blocking::documents::session::AttachmentsSessionOperations).
    pub fn send<O: Operation>(&self, operation: O) -> Result<<O::Command as RavenCommand>::Result> {
        self.runtime.block_on(self.inner.send(operation))
    }

    /// Same as [`send_with_session_info`](AsyncOperationExecutor::send_with_session_info) in
    /// the async API.
    pub fn send_with_session_info<O: Operation>(
        &self,
        operation: O,
        session_info: Option<&SessionInfo>,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        self.runtime
            .block_on(self.inner.send_with_session_info(operation, session_info))
    }

    /// Same as [`start`](AsyncOperationExecutor::start) in the async API: starts an operation
    /// that runs on the server and returns a handle to wait for it.
    pub fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: Operation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let handle = self.runtime.block_on(self.inner.start(operation))?;
        Ok(OperationHandle::new(handle, self.runtime.clone()))
    }

    /// Same as [`start_with_session_info`](AsyncOperationExecutor::start_with_session_info) in
    /// the async API.
    pub fn start_with_session_info<O>(
        &self,
        operation: O,
        session_info: Option<&SessionInfo>,
    ) -> Result<OperationHandle>
    where
        O: Operation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let handle = self
            .runtime
            .block_on(self.inner.start_with_session_info(operation, session_info))?;
        Ok(OperationHandle::new(handle, self.runtime.clone()))
    }

    /// Same as [`send_patch`](AsyncOperationExecutor::send_patch) in the async API.
    pub fn send_patch(&self, operation: PatchOperation) -> Result<PatchStatus> {
        self.runtime.block_on(self.inner.send_patch(operation))
    }

    /// Same as [`send_patch_with_session_info`](AsyncOperationExecutor::send_patch_with_session_info)
    /// in the async API.
    pub fn send_patch_with_session_info(
        &self,
        operation: PatchOperation,
        session_info: Option<&SessionInfo>,
    ) -> Result<PatchStatus> {
        self.runtime.block_on(
            self.inner
                .send_patch_with_session_info(operation, session_info),
        )
    }

    /// Same as [`send_patch_for`](AsyncOperationExecutor::send_patch_for) in the async API.
    pub fn send_patch_for<T: DeserializeOwned>(
        &self,
        operation: PatchOperation,
    ) -> Result<PatchOperationResult<T>> {
        self.runtime.block_on(self.inner.send_patch_for(operation))
    }

    /// Same as
    /// [`send_patch_for_with_session_info`](AsyncOperationExecutor::send_patch_for_with_session_info)
    /// in the async API.
    pub fn send_patch_for_with_session_info<T: DeserializeOwned>(
        &self,
        operation: PatchOperation,
        session_info: Option<&SessionInfo>,
    ) -> Result<PatchOperationResult<T>> {
        self.runtime.block_on(
            self.inner
                .send_patch_for_with_session_info(operation, session_info),
        )
    }
}

/// The blocking form of [`crate::documents::operations::MaintenanceOperationExecutor`]:
/// sends maintenance operations to a database, and server operations through
/// [`server`](Self::server); from
/// [`DocumentStore::maintenance`](crate::blocking::DocumentStore::maintenance).
#[derive(Debug, Clone)]
pub struct MaintenanceOperationExecutor {
    inner: AsyncMaintenanceOperationExecutor,
    runtime: Runtime,
}

impl MaintenanceOperationExecutor {
    pub(crate) fn new(inner: AsyncMaintenanceOperationExecutor, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// Same as [`server`](AsyncMaintenanceOperationExecutor::server) in the async API.
    pub fn server(&self) -> ServerOperationExecutor {
        ServerOperationExecutor::new(self.inner.server(), self.runtime.clone())
    }

    /// Same as [`for_database`](AsyncMaintenanceOperationExecutor::for_database) in the async
    /// API.
    pub fn for_database(&self, database_name: &str) -> Self {
        Self::new(self.inner.for_database(database_name), self.runtime.clone())
    }

    /// Same as [`for_node`](AsyncMaintenanceOperationExecutor::for_node) in the async API.
    pub fn for_node(&self, node_tag: &str) -> Self {
        Self::new(self.inner.for_node(node_tag), self.runtime.clone())
    }

    /// Same as [`for_shard`](AsyncMaintenanceOperationExecutor::for_shard) in the async API.
    pub fn for_shard(&self, shard_number: i32) -> Result<Self> {
        Ok(Self::new(
            self.inner.for_shard(shard_number)?,
            self.runtime.clone(),
        ))
    }

    /// Same as [`send`](AsyncMaintenanceOperationExecutor::send) in the async API.
    pub fn send<O: MaintenanceOperation>(
        &self,
        operation: O,
    ) -> Result<<O::Command as RavenCommand>::Result> {
        self.runtime.block_on(self.inner.send(operation))
    }

    /// Same as [`start`](AsyncMaintenanceOperationExecutor::start) in the async API.
    pub fn start<O>(&self, operation: O) -> Result<OperationHandle>
    where
        O: MaintenanceOperation,
        O::Command: RavenCommand<Result = OperationIdResult>,
    {
        let handle = self.runtime.block_on(self.inner.start(operation))?;
        Ok(OperationHandle::new(handle, self.runtime.clone()))
    }
}

/// The blocking form of [`crate::documents::operations::OperationHandle`]: an operation
/// running on the server, from the executors' `start`.
#[derive(Debug, Clone)]
#[must_use = "an operation keeps running on the server; wait for it to see its result"]
pub struct OperationHandle {
    inner: AsyncOperationHandle,
    runtime: Runtime,
}

impl OperationHandle {
    pub(crate) fn new(inner: AsyncOperationHandle, runtime: Runtime) -> Self {
        Self { inner, runtime }
    }

    /// The async handle this one wraps.
    pub fn as_async(&self) -> &AsyncOperationHandle {
        &self.inner
    }

    /// Same as [`id`](AsyncOperationHandle::id) in the async API.
    pub fn id(&self) -> i64 {
        self.inner.id()
    }

    /// Same as [`node_tag`](AsyncOperationHandle::node_tag) in the async API.
    pub fn node_tag(&self) -> Option<&str> {
        self.inner.node_tag()
    }

    /// Same as [`on_progress`](AsyncOperationHandle::on_progress) in the async API. The
    /// handler runs inside the runtime: it must not call the blocking API.
    pub fn on_progress(self, handler: impl Fn(&OperationProgress) + Send + Sync + 'static) -> Self {
        Self {
            inner: self.inner.on_progress(handler),
            ..self
        }
    }

    /// Same as [`wait_for_completion`](AsyncOperationHandle::wait_for_completion) in the async
    /// API: blocks until the operation completes and returns its result.
    pub fn wait_for_completion(&self) -> Result<Option<OperationResult>> {
        self.runtime.block_on(self.inner.wait_for_completion())
    }

    /// Same as
    /// [`wait_for_completion_with_timeout`](AsyncOperationHandle::wait_for_completion_with_timeout)
    /// in the async API.
    pub fn wait_for_completion_with_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Option<OperationResult>> {
        self.runtime
            .block_on(self.inner.wait_for_completion_with_timeout(timeout))
    }

    /// Same as [`kill`](AsyncOperationHandle::kill) in the async API.
    pub fn kill(&self) -> Result<()> {
        self.runtime.block_on(self.inner.kill())
    }
}
