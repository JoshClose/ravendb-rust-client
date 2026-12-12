//! Port of `Raven.Client/ServerWide/Operations/RestoreBackupOperation.cs`.
//!
//! The restore configurations live with the backups:
//! [`documents::operations::backups`](crate::documents::operations::backups).

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::OperationIdResult;
use crate::documents::operations::backups::RestoreConfiguration;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};

/// Restores a backup into a new database (C#'s `RestoreBackupOperation`), as a long-running
/// server operation: send it with
/// [`ServerOperationExecutor::start`](super::ServerOperationExecutor::start).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::backups::RestoreBackupConfiguration;
/// use ravendb_client::server_wide::operations::RestoreBackupOperation;
///
/// let configuration = RestoreBackupConfiguration::new(
///     "Northwind-restored",
///     "/var/backups/northwind/2026-12-11-02-00-00.ravendb-Northwind-A-backup",
/// );
/// let operation = store
///     .maintenance()
///     .server()
///     .start(RestoreBackupOperation::new(configuration))
///     .await?;
/// operation.wait_for_completion().await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct RestoreBackupOperation {
    configuration: RestoreConfiguration,
    node_tag: Option<String>,
}

impl RestoreBackupOperation {
    /// Port of `RestoreBackupOperation(restoreConfiguration)`.
    pub fn new(configuration: impl Into<RestoreConfiguration>) -> Self {
        Self {
            configuration: configuration.into(),
            node_tag: None,
        }
    }

    /// Port of `RestoreBackupOperation(restoreConfiguration, nodeTag)`: restores on the given
    /// node.
    pub fn on_node(
        configuration: impl Into<RestoreConfiguration>,
        node_tag: impl Into<String>,
    ) -> Self {
        Self {
            configuration: configuration.into(),
            node_tag: Some(node_tag.into()),
        }
    }

    /// Port of `NodeTag`.
    pub fn node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

impl ServerOperation for RestoreBackupOperation {
    type Command = RestoreBackupCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<RestoreBackupCommand> {
        Ok(RestoreBackupCommand {
            body: RequestBody::json(&self.configuration)?,
            node_tag: self.node_tag.clone(),
            result: None,
        })
    }
}

/// `POST /admin/restore/database` (C#'s internal `RestoreBackupOperation.RestoreBackupCommand`).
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
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the restore operation id", e))?,
        );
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
    use crate::documents::operations::backups::RestoreBackupConfiguration;

    #[test]
    fn reads_the_operation_id() {
        let operation = RestoreBackupOperation::on_node(
            RestoreBackupConfiguration::new("restored", "/tmp/b"),
            "A",
        );
        assert_eq!(operation.node_tag(), Some("A"));
        let mut command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert!(matches!(
            command.clone().set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
        // Captured from a 6.2.24 server.
        command
            .set_response(Some(br#"{"OperationId":1,"OperationNodeTag":"A"}"#), false)
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.operation_id, 1);
        assert_eq!(result.operation_node_tag.as_deref(), Some("A"));
    }
}
