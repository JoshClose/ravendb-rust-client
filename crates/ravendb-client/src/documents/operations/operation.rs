//! Port of `Raven.Client/Documents/Operations/Operation.cs`, `OperationIdResult.cs`,
//! `OperationStatusChange.cs`, `OperationStatusFetchMode.cs` and
//! `Raven.Client/ServerWide/Operations/ServerWideOperation.cs`.
//!
//! A database operation's handle waits through the Changes API when the conventions'
//! [`operation_status_fetch_mode`](crate::documents::conventions::DocumentConventions::operation_status_fetch_mode)
//! is [`OperationStatusFetchMode::ChangesApi`] (the default): it subscribes to the
//! operation's status changes on the node running it, reads the state once (the operation may
//! have finished before the subscription), and again after each reconnection. It polls the
//! state every second instead (C#'s `Polling` mode, ADR-0007) when the mode says so, for
//! server-wide operations (as C#), and when the Changes API isn't available: the executor
//! wasn't created by a [`DocumentStore`](crate::DocumentStore), the operation has no node
//! tag, or the WebSocket can't connect within 15 seconds.

use super::{OperationProgress, OperationResult, OperationState, OperationStatus};
use crate::documents::changes::SingleNodeDatabaseChanges;
use crate::documents::commands::{KillOperationCommand, KillServerOperationCommand};
use crate::documents::operations::get_operation_state::GetOperationStateCommand;
use crate::exceptions::dispatcher::{self, ExceptionSchema};
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RequestExecutor};
use crate::server_wide::operations::GetServerWideOperationStateCommand;
use futures_util::StreamExt as _;
use http::StatusCode;
use serde::Deserialize;
use std::fmt;
use std::sync::Arc;
use std::time::Duration;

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

/// Port of `OperationStatusChange`: a status change of a long-running operation, sent by the
/// Changes API (see
/// [`SingleNodeDatabaseChanges::for_operation_id`](crate::documents::changes::SingleNodeDatabaseChanges::for_operation_id)).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OperationStatusChange {
    /// The operation's id.
    #[serde(default)]
    pub operation_id: i64,
    /// The operation's state.
    pub state: OperationState,
}

impl fmt::Display for OperationStatusChange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Operation {}: {}", self.operation_id, self.state.status)
    }
}

/// Port of `OperationStatusFetchMode`: how an [`OperationHandle`] learns that its operation
/// completed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum OperationStatusFetchMode {
    /// Through the Changes API (the default), falling back to polling when the WebSocket
    /// can't connect.
    #[default]
    ChangesApi,
    /// By reading the operation's state every second; for systems that can't use WebSockets.
    Polling,
}

/// How long a handle waits for the Changes API to connect before it polls instead.
const CHANGES_CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// The polling interval between two state requests (C#'s polling mode).
const POLL_INTERVAL: Duration = Duration::from_secs(1);
/// How often a missing state is retried before giving up, and the delay between tries.
const STATE_ATTEMPTS: usize = 10;
const STATE_RETRY_DELAY: Duration = Duration::from_millis(500);

type ProgressHandler = Arc<dyn Fn(&OperationProgress) + Send + Sync>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Database,
    ServerWide,
}

/// A long-running operation on the server (C#'s `Operation` class, renamed because
/// [`Operation`](crate::documents::operations::Operation) is the trait for `IOperation<T>`;
/// server-wide operations, C#'s `ServerWideOperation`, use the same type).
///
/// Executors return one from `start`:
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::DeleteByQueryOperation;
///
/// let operation = store
///     .operations()
///     .start(DeleteByQueryOperation::new("from Orders where Freight < 1"))
///     .await?;
/// let result = operation.wait_for_completion().await?;
/// # Ok(()) }
/// ```
#[derive(Clone)]
pub struct OperationHandle {
    request_executor: Arc<RequestExecutor>,
    id: i64,
    node_tag: Option<String>,
    kind: Kind,
    on_progress: Option<ProgressHandler>,
}

impl fmt::Debug for OperationHandle {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OperationHandle")
            .field("id", &self.id)
            .field("node_tag", &self.node_tag)
            .field("server_wide", &(self.kind == Kind::ServerWide))
            .finish_non_exhaustive()
    }
}

impl OperationHandle {
    /// Port of `Operation(requestExecutor, changes, conventions, id, nodeTag)`: a handle for
    /// the database operation `id`, running on `node_tag`, whose state is read through
    /// `request_executor`.
    pub fn new(request_executor: Arc<RequestExecutor>, id: i64, node_tag: Option<String>) -> Self {
        Self {
            request_executor,
            id,
            node_tag,
            kind: Kind::Database,
            on_progress: None,
        }
    }

    /// Port of `ServerWideOperation(requestExecutor, conventions, id, nodeTag)`: a handle for
    /// the server-wide operation `id`; `request_executor` is a cluster request executor.
    pub fn server_wide(
        request_executor: Arc<RequestExecutor>,
        id: i64,
        node_tag: Option<String>,
    ) -> Self {
        Self {
            kind: Kind::ServerWide,
            ..Self::new(request_executor, id, node_tag)
        }
    }

    /// Port of `Id`.
    pub fn id(&self) -> i64 {
        self.id
    }

    /// Port of `NodeTag`: the node running the operation.
    pub fn node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }

    /// Port of `OnProgressChanged`: called with the progress each time the state is read
    /// while the operation runs.
    pub fn on_progress(
        mut self,
        handler: impl Fn(&OperationProgress) + Send + Sync + 'static,
    ) -> Self {
        self.on_progress = Some(Arc::new(handler));
        self
    }

    /// Port of `WaitForCompletionAsync()`: waits until the operation completes, and returns
    /// its result.
    ///
    /// It follows the operation through the Changes API (on the node running it, see
    /// [`SingleNodeDatabaseChanges::for_operation_id`]), reading the state once after
    /// subscribing and again after each reconnection. It polls the state every second instead
    /// when the conventions'
    /// [`operation_status_fetch_mode`](crate::documents::conventions::DocumentConventions::operation_status_fetch_mode)
    /// is [`OperationStatusFetchMode::Polling`], for server-wide operations, and when the
    /// Changes API isn't available: the executor wasn't created by a
    /// [`DocumentStore`](crate::DocumentStore), the operation has no node tag, or the
    /// WebSocket can't connect within 15 seconds.
    ///
    /// A faulted operation returns the error the server reported (mapped as the request
    /// executor maps errors); a killed one returns [`Error::OperationCanceled`] ("Operation
    /// '…' was canceled.").
    pub async fn wait_for_completion(&self) -> Result<Option<OperationResult>> {
        if self.kind == Kind::Database
            && self
                .request_executor
                .conventions()
                .operation_status_fetch_mode()
                == OperationStatusFetchMode::ChangesApi
            && let Some(changes) = self.connect_changes().await
            && let Some(outcome) = self.wait_with_changes(&changes).await
        {
            return outcome;
        }
        self.poll().await
    }

    /// The store's Changes API for the node running the operation, connected; `None` when it
    /// isn't available.
    async fn connect_changes(&self) -> Option<SingleNodeDatabaseChanges> {
        let node_tag = self.node_tag.as_deref().filter(|tag| !tag.is_empty())?;
        let changes = self
            .request_executor
            .changes_factory()?
            .changes(node_tag)
            .ok()?;
        match tokio::time::timeout(CHANGES_CONNECT_TIMEOUT, changes.ensure_connected_now()).await {
            Ok(Ok(())) => Some(changes),
            Ok(Err(error)) => {
                tracing::debug!(operation = self.id, %error, "the Changes API can't connect; polling");
                None
            }
            Err(_) => {
                tracing::debug!(
                    operation = self.id,
                    "the Changes API didn't connect in time; polling"
                );
                None
            }
        }
    }

    /// C#'s `ChangesApi` mode of `Process`, with `OnNext`, `OnError` and the reconnection
    /// handler. `None` means the Changes API stopped working: poll instead.
    async fn wait_with_changes(
        &self,
        changes: &SingleNodeDatabaseChanges,
    ) -> Option<Result<Option<OperationResult>>> {
        loop {
            let mut subscription = changes.for_operation_id(self.id).ok()?;
            subscription.ensure_subscribed_now().await.ok()?;
            let mut reconnects = changes.reconnects();
            reconnects.borrow_and_update();
            // The operation started before the subscription, so it may already be done.
            let state = match self.fetch_operation_status().await {
                Ok(state) => state,
                Err(error) => return Some(Err(error)),
            };
            let Some(state) = state else {
                return Some(Err(self.no_state()));
            };
            if let Some(outcome) = self.on_state(state) {
                return Some(outcome);
            }
            loop {
                tokio::select! {
                    change = subscription.next() => match change {
                        Some(Ok(change)) => {
                            if let Some(outcome) = self.on_state(change.state) {
                                return Some(outcome);
                            }
                        }
                        Some(Err(Error::ChangeProcessing { .. })) => {}
                        // C#'s OnError: subscribe again.
                        Some(Err(_)) => break,
                        // The changes were closed.
                        None => return None,
                    },
                    reconnected = reconnects.changed() => {
                        if reconnected.is_err() {
                            return None;
                        }
                        // Changes may have been missed while disconnected.
                        match self.fetch_operation_status().await {
                            Ok(Some(state)) => {
                                if let Some(outcome) = self.on_state(state) {
                                    return Some(outcome);
                                }
                            }
                            Ok(None) => {}
                            Err(error) => return Some(Err(error)),
                        }
                    }
                }
            }
        }
    }

    /// C#'s `Polling` mode of `Process`.
    async fn poll(&self) -> Result<Option<OperationResult>> {
        loop {
            let Some(state) = self.fetch_operation_status().await? else {
                return Err(self.no_state());
            };
            if let Some(outcome) = self.on_state(state) {
                return outcome;
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
    }

    /// Port of `OnNext`: reports progress, or the outcome once the operation finished.
    fn on_state(&self, state: OperationState) -> Option<Result<Option<OperationResult>>> {
        match state.status {
            OperationStatus::InProgress => {
                if let (Some(handler), Some(progress)) = (&self.on_progress, &state.progress) {
                    handler(progress);
                }
                None
            }
            OperationStatus::Completed => Some(Ok(state.result)),
            OperationStatus::Faulted => Some(Err(self.fault(state.result))),
            OperationStatus::Canceled => Some(Err(Error::OperationCanceled {
                message: format!("Operation '{}' was canceled.", self.id),
            })),
            OperationStatus::Unknown(status) => Some(Err(Error::invalid_operation(format!(
                "Operation '{}' has an unknown status '{status}'.",
                self.id
            )))),
        }
    }

    fn no_state(&self) -> Error {
        Error::invalid_operation(format!(
            "Could not fetch state of operation '{}' from node '{}'.",
            self.id,
            self.node_tag.as_deref().unwrap_or_default()
        ))
    }

    /// Port of `WaitForCompletionAsync(TimeSpan? timeout)`: like
    /// [`wait_for_completion`](Self::wait_for_completion), failing with [`Error::Timeout`]
    /// if the operation hasn't completed after `timeout`. The operation keeps running.
    pub async fn wait_for_completion_with_timeout(
        &self,
        timeout: Duration,
    ) -> Result<Option<OperationResult>> {
        match tokio::time::timeout(timeout, self.wait_for_completion()).await {
            Ok(result) => result,
            Err(_) => Err(Error::Timeout {
                message: self.add_timeout_reason(format!(
                    "Did not get a reply for operation '{}'.",
                    self.id
                )),
            }),
        }
    }

    /// Port of `KillAsync`: cancels the operation on the server.
    pub async fn kill(&self) -> Result<()> {
        match self.kind {
            Kind::Database => {
                let mut command = KillOperationCommand::new(self.id, self.node_tag.as_deref());
                self.request_executor.execute(&mut command, None).await
            }
            Kind::ServerWide => {
                let mut command =
                    KillServerOperationCommand::new(self.id, self.node_tag.as_deref());
                self.request_executor.execute(&mut command, None).await
            }
        }
    }

    /// Port of `FetchOperationStatus`: reads the state, retrying a few times while the server
    /// doesn't know the operation yet (it may still be registering it).
    async fn fetch_operation_status(&self) -> Result<Option<OperationState>> {
        for attempt in 0..STATE_ATTEMPTS {
            let state = match self.kind {
                Kind::Database => {
                    let mut command =
                        GetOperationStateCommand::new(self.id, self.node_tag.as_deref());
                    self.request_executor.execute(&mut command, None).await?;
                    command.into_result()
                }
                Kind::ServerWide => {
                    let mut command =
                        GetServerWideOperationStateCommand::new(self.id, self.node_tag.as_deref());
                    self.request_executor.execute(&mut command, None).await?;
                    command.into_result()
                }
            };
            if state.is_some() {
                return Ok(state);
            }
            if attempt + 1 < STATE_ATTEMPTS {
                tokio::time::sleep(STATE_RETRY_DELAY).await;
            }
        }
        Ok(None)
    }

    /// The error of a faulted operation (C#'s `ExceptionDispatcher.Get` on the
    /// `OperationExceptionResult`).
    fn fault(&self, result: Option<OperationResult>) -> Error {
        let Some(OperationResult::Exception(error)) = result else {
            return Error::invalid_operation(format!(
                "Operation '{}' faulted without an exception result.",
                self.id
            ));
        };
        let url = self
            .request_executor
            .node_selector()
            .and_then(|selector| selector.preferred_node().ok())
            .map(|(_, node)| node.url);
        let status =
            StatusCode::from_u16(error.status_code).unwrap_or(StatusCode::INTERNAL_SERVER_ERROR);
        dispatcher::get(
            ExceptionSchema {
                url,
                type_name: error.type_name,
                message: error.message,
                error: error.error,
            },
            status,
        )
    }

    /// Port of `AddTimeoutReasonMessageIfNecessary`.
    pub(crate) fn add_timeout_reason(&self, message: String) -> String {
        let global = self
            .request_executor
            .conventions()
            .global_http_client_timeout();
        match self.request_executor.default_timeout() {
            Some(timeout) if timeout != global => format!(
                "{message} We noticed that request executor is set to timeout by default after '{}' which might be a reason of the failure. This setting might be controlled via the DocumentConventions request_timeout convention or directly via RequestExecutor::set_default_timeout.",
                crate::serde::format_time_span(&timeout)
            ),
            _ => message,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_operation_id_results() {
        let result: OperationIdResult = serde_json::from_str(include_str!(
            "../../../tests/fixtures/commands/responses/operation_id_result.json"
        ))
        .unwrap();
        assert_eq!(result.operation_id, 2);
        assert_eq!(result.operation_node_tag.as_deref(), Some("A"));
    }

    #[test]
    fn faulted_results_map_to_errors() {
        let executor = RequestExecutor::create(
            &["http://127.0.0.1:1"],
            "db",
            None,
            crate::documents::conventions::DocumentConventions::default(),
        )
        .unwrap();
        let handle = OperationHandle::new(executor, 7, Some("A".to_owned()));
        let state: OperationState = serde_json::from_str(include_str!(
            "../../../tests/fixtures/commands/responses/operation_state_faulted.json"
        ))
        .unwrap();
        let error = handle.fault(state.result);
        assert!(matches!(error, Error::JavaScript { .. }), "{error:?}");
        assert!(matches!(handle.fault(None), Error::InvalidOperation { .. }));
        assert_eq!(handle.id(), 7);
        assert_eq!(handle.node_tag(), Some("A"));
        assert!(format!("{handle:?}").contains("id: 7"));
    }
}
