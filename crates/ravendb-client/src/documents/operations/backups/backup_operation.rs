//! Port of `Raven.Client/Documents/Operations/Backups/BackupOperation.cs`.

use super::start_backup::read_backup_started;
use super::{BackupConfiguration, PeriodicBackupConfiguration};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::{MaintenanceOperation, OperationIdResult};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};

/// Runs a one-time backup (C#'s `BackupOperation`), outside any periodic backup task. Send it
/// with [`start`](crate::documents::operations::MaintenanceOperationExecutor::start) and wait
/// for the handle; its result reads with
/// [`BackupResult::from_operation_result`](super::BackupResult::from_operation_result).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::backups::{
///     BackupConfiguration, BackupOperation, BackupResult, BackupType,
/// };
///
/// let configuration = BackupConfiguration::local(BackupType::Backup, "/var/backups/once");
/// let operation = store
///     .maintenance()
///     .start(BackupOperation::new(configuration)?)
///     .await?;
/// let result = operation.wait_for_completion().await?;
/// let backup = result.as_ref().and_then(BackupResult::from_operation_result);
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct BackupOperation {
    body: Configuration,
}

#[derive(Debug, Clone)]
enum Configuration {
    Plain(BackupConfiguration),
    Periodic(PeriodicBackupConfiguration),
}

const NO_DESTINATIONS: &str = "Cannot start the one-time backup using the provided configuration since the backup configuration defines no destinations.";

impl BackupOperation {
    /// Port of `BackupOperation(backupConfiguration)`. Fails, as C# does, when the
    /// configuration has no usable destination.
    pub fn new(configuration: BackupConfiguration) -> Result<Self> {
        if !configuration.has_backup() {
            return Err(Error::invalid_operation(NO_DESTINATIONS));
        }
        Ok(Self {
            body: Configuration::Plain(configuration),
        })
    }

    /// `BackupOperation(backupConfiguration)` with a periodic backup task's configuration
    /// (C# accepts the subclass): a one-time backup with the task's settings, sent with all
    /// of its properties.
    pub fn from_periodic(configuration: PeriodicBackupConfiguration) -> Result<Self> {
        if !configuration.has_backup() {
            return Err(Error::invalid_operation(NO_DESTINATIONS));
        }
        Ok(Self {
            body: Configuration::Periodic(configuration),
        })
    }
}

impl MaintenanceOperation for BackupOperation {
    type Command = BackupCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        let body = match &self.body {
            Configuration::Plain(configuration) => RequestBody::json(configuration)?,
            Configuration::Periodic(configuration) => RequestBody::json(configuration)?,
        };
        Ok(BackupCommand { body, result: None })
    }
}

/// `POST /databases/{database}/admin/backup?` (C#'s internal `BackupOperation.BackupCommand`).
#[derive(Debug, Clone)]
pub struct BackupCommand {
    body: RequestBody,
    result: Option<OperationIdResult>,
}

impl RavenCommand for BackupCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/backup?",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_backup_started(response)?);
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "BackupCommand")
    }
}
