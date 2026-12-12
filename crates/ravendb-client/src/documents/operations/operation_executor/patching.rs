//! Port of `Raven.Client/Documents/Operations/OperationExecutor.Patching.cs`.

use super::OperationExecutor;
use crate::documents::operations::{PatchOperation, PatchOperationResult, PatchStatus};
use crate::documents::session::SessionInfo;
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use serde::de::DeserializeOwned;

impl OperationExecutor {
    /// Port of `SendAsync(PatchOperation)`: runs the patch and returns its status
    /// ([`PatchStatus::NotModified`] when the script changed nothing,
    /// [`PatchStatus::DocumentDoesNotExist`] when there is no such document).
    pub async fn send_patch(&self, operation: PatchOperation) -> Result<PatchStatus> {
        self.send_patch_with_session_info(operation, None).await
    }

    /// Port of `SendAsync(PatchOperation, sessionInfo)`.
    pub async fn send_patch_with_session_info(
        &self,
        operation: PatchOperation,
        session_info: Option<&SessionInfo>,
    ) -> Result<PatchStatus> {
        let executor = self.request_executor()?;
        let command = self.execute(&executor, operation, session_info).await?;
        command.status().ok_or_else(Error::invalid_response)
    }

    /// Port of `SendAsync<TEntity>(PatchOperation<TEntity>)`: runs the patch and returns its
    /// status and the patched document, deserialized as `T`.
    pub async fn send_patch_for<T: DeserializeOwned>(
        &self,
        operation: PatchOperation,
    ) -> Result<PatchOperationResult<T>> {
        self.send_patch_for_with_session_info(operation, None).await
    }

    /// Port of `SendAsync<TEntity>(PatchOperation<TEntity>, sessionInfo)`.
    pub async fn send_patch_for_with_session_info<T: DeserializeOwned>(
        &self,
        operation: PatchOperation,
        session_info: Option<&SessionInfo>,
    ) -> Result<PatchOperationResult<T>> {
        let executor = self.request_executor()?;
        let command = self.execute(&executor, operation, session_info).await?;
        let status = command.status().ok_or_else(Error::invalid_response)?;
        let document = match command.into_result() {
            Some(result) => result
                .modified_document
                .filter(|document| !document.is_null())
                .map(|document| {
                    serde_json::from_value(document)
                        .map_err(|e| Error::deserialization("the patched document", e))
                })
                .transpose()?,
            None => None,
        };
        Ok(PatchOperationResult { status, document })
    }
}
