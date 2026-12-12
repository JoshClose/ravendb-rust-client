//! Port of `Raven.Client/ServerWide/Operations/RestoreBackupOperation.cs`.
//!
//! Partial: the restore configurations (`RestoreBackupConfiguration`,
//! `RestoreFromS3Configuration`, …) are ported with the backup tasks (Phase 7); until then any
//! serializable value with their PascalCase fields is accepted. The operation's result
//! (`RestoreResult`, `RestoreProgress`) derives from `SmugglerResult` and is read as
//! [`OperationResult::Other`](crate::documents::operations::OperationResult::Other) until
//! the smuggler is ported.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::OperationIdResult;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use serde::Serialize;

/// Restores a database from a backup (C#'s `RestoreBackupOperation`); send it with `start`
/// to wait for it.
#[derive(Debug, Clone)]
pub struct RestoreBackupOperation {
    configuration: RequestBody,
    node_tag: Option<String>,
}

impl RestoreBackupOperation {
    /// Port of `RestoreBackupOperation(restoreConfiguration)`: the configuration is a
    /// `RestoreBackupConfigurationBase` (`DatabaseName`, `BackupLocation`, `Type`, …).
    pub fn new<C: Serialize + ?Sized>(configuration: &C) -> Result<Self> {
        Ok(Self {
            configuration: RequestBody::json(configuration)?,
            node_tag: None,
        })
    }

    /// Port of `RestoreBackupOperation(restoreConfiguration, nodeTag)`: restore on this node.
    #[must_use]
    pub fn on_node(mut self, node_tag: impl Into<String>) -> Self {
        self.node_tag = Some(node_tag.into());
        self
    }
}

impl ServerOperation for RestoreBackupOperation {
    type Command = RestoreBackupCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<RestoreBackupCommand> {
        Ok(RestoreBackupCommand {
            body: self.configuration.clone(),
            node_tag: self.node_tag.clone(),
            result: None,
        })
    }
}

/// `POST /admin/restore/database` (C#'s internal `RestoreBackupCommand`).
#[derive(Debug, Clone)]
pub struct RestoreBackupCommand {
    body: RequestBody,
    node_tag: Option<String>,
    result: Option<OperationIdResult>,
}

impl RavenCommand for RestoreBackupCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/admin/restore/database", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the operation id")?);
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "RestoreBackupCommand")
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_operation_id() {
        let mut command = RestoreBackupOperation::new(&serde_json::json!({"DatabaseName": "db"}))
            .unwrap()
            .on_node("B")
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert_eq!(command.selected_node_tag(), Some("B"));
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(Some(br#"{"OperationId":7,"OperationNodeTag":"B"}"#), false)
            .unwrap();
        assert_eq!(command.into_result().operation_id, 7);
    }
}
