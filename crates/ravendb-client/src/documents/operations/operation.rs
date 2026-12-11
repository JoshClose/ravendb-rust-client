//! Port of `Raven.Client/Documents/Operations/Operation.cs`, `OperationIdResult.cs` and
//! `Raven.Client/ServerWide/Operations/ServerWideOperation.cs`.
//!
//! The handle polls the operation's state (C#'s `OperationStatusFetchMode.Polling`), as
//! ADR-0007 decides until the Changes API arrives in Phase 6.

use super::{OperationProgress, OperationResult, OperationState, OperationStatus};
use crate::documents::commands::{KillOperationCommand, KillServerOperationCommand};
use crate::documents::operations::get_operation_state::GetOperationStateCommand;
use crate::exceptions::dispatcher::{self, ExceptionSchema};
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RequestExecutor};
use crate::server_wide::operations::GetServerWideOperationStateCommand;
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

    /// Port of `WaitForCompletionAsync()`: polls the operation's state every second until it
    /// completes, and returns its result.
    ///
    /// A faulted operation returns the error the server reported (mapped as the request
    /// executor maps errors); a killed one returns [`Error::InvalidOperation`]
    /// ("Operation '…' was canceled.").
    pub async fn wait_for_completion(&self) -> Result<Option<OperationResult>> {
        loop {
            let Some(state) = self.fetch_operation_status().await? else {
                return Err(Error::invalid_operation(format!(
                    "Could not fetch state of operation '{}' from node '{}'.",
                    self.id,
                    self.node_tag.as_deref().unwrap_or_default()
                )));
            };
            match state.status {
                OperationStatus::InProgress => {
                    if let (Some(handler), Some(progress)) = (&self.on_progress, &state.progress) {
                        handler(progress);
                    }
                }
                OperationStatus::Completed => return Ok(state.result),
                OperationStatus::Faulted => return Err(self.fault(state.result)),
                OperationStatus::Canceled => {
                    return Err(Error::invalid_operation(format!(
                        "Operation '{}' was canceled.",
                        self.id
                    )));
                }
                OperationStatus::Unknown(status) => {
                    return Err(Error::invalid_operation(format!(
                        "Operation '{}' has an unknown status '{status}'.",
                        self.id
                    )));
                }
            }
            tokio::time::sleep(POLL_INTERVAL).await;
        }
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
    fn add_timeout_reason(&self, message: String) -> String {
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
