//! Port of
//! `Raven.Client/ServerWide/Operations/Configuration/ServerWideBackupConfiguration.cs`,
//! `GetServerWideBackupConfigurationOperation.cs`,
//! `GetServerWideBackupConfigurationsOperation.cs` and
//! `PutServerWideBackupConfigurationOperation.cs` (with
//! `PutServerWideBackupConfigurationResponse`).
//!
//! C#'s base class `PeriodicBackupConfiguration` becomes the flattened
//! [`configuration`](ServerWideBackupConfiguration::configuration) field, which the struct
//! dereferences to.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::backups::PeriodicBackupConfiguration;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::operations::ongoing_tasks::{
    OngoingTaskType, ServerWideTask, ServerWideTaskResponse, parse_single_task, parse_tasks,
    tasks_url,
};
use crate::server_wide::support::parse;
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};
use std::ops::{Deref, DerefMut};

/// Port of `PutServerWideBackupConfigurationResponse`.
pub type PutServerWideBackupConfigurationResponse = ServerWideTaskResponse;

/// Port of `ServerWideBackupConfiguration`: a periodic backup defined for every database of
/// the server (but the excluded ones).
///
/// ```
/// use ravendb_client::documents::operations::backups::{
///     BackupConfiguration, BackupType, PeriodicBackupConfiguration,
/// };
/// use ravendb_client::server_wide::operations::configuration::ServerWideBackupConfiguration;
///
/// let mut task = PeriodicBackupConfiguration::new(
///     "nightly",
///     BackupConfiguration::local(BackupType::Backup, "/var/backups"),
/// );
/// task.full_backup_frequency = Some("0 2 * * *".into());
/// let backup = ServerWideBackupConfiguration::new(task).excluding(["Scratch"]);
/// assert_eq!(backup.name.as_deref(), Some("nightly")); // dereferences to the task
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ServerWideBackupConfiguration {
    /// Port of `ExcludedDatabases`: databases that don't get the backup.
    #[serde(default)]
    pub excluded_databases: Option<Vec<String>>,
    /// The properties of the base class, `PeriodicBackupConfiguration` (`Name`, `TaskId`,
    /// `FullBackupFrequency`, `LocalSettings`, …).
    #[serde(flatten)]
    pub configuration: PeriodicBackupConfiguration,
}

impl ServerWideBackupConfiguration {
    /// A server-wide backup that runs `configuration` on every database. The server prefixes
    /// the task name with `Server Wide Backup`.
    pub fn new(configuration: PeriodicBackupConfiguration) -> Self {
        Self {
            excluded_databases: None,
            configuration,
        }
    }

    /// Sets [`excluded_databases`](Self::excluded_databases).
    #[must_use]
    pub fn excluding<I, S>(mut self, databases: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.excluded_databases = Some(databases.into_iter().map(Into::into).collect());
        self
    }
}

impl Deref for ServerWideBackupConfiguration {
    type Target = PeriodicBackupConfiguration;

    fn deref(&self) -> &PeriodicBackupConfiguration {
        &self.configuration
    }
}

impl DerefMut for ServerWideBackupConfiguration {
    fn deref_mut(&mut self) -> &mut PeriodicBackupConfiguration {
        &mut self.configuration
    }
}

impl ServerWideTask for ServerWideBackupConfiguration {
    fn excluded_databases(&self) -> Option<&[String]> {
        self.excluded_databases.as_deref()
    }
}

/// Gets every server-wide backup (C#'s `GetServerWideBackupConfigurationsOperation`). `None`
/// if the server sent nothing.
#[derive(Debug, Clone, Default)]
pub struct GetServerWideBackupConfigurationsOperation;

impl GetServerWideBackupConfigurationsOperation {
    /// Port of `GetServerWideBackupConfigurationsOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl ServerOperation for GetServerWideBackupConfigurationsOperation {
    type Command = GetServerWideBackupConfigurationsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetServerWideBackupConfigurationsCommand> {
        Ok(GetServerWideBackupConfigurationsCommand { result: None })
    }
}

/// `GET /admin/configuration/server-wide/tasks?type=Backup` (C#'s private
/// `GetServerWideBackupConfigurationsCommand`).
#[derive(Debug, Clone)]
pub struct GetServerWideBackupConfigurationsCommand {
    result: Option<Vec<ServerWideBackupConfiguration>>,
}

impl RavenCommand for GetServerWideBackupConfigurationsCommand {
    type Result = Option<Vec<ServerWideBackupConfiguration>>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(tasks_url(
            node,
            &OngoingTaskType::Backup,
            None,
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_tasks(response, "the server-wide backups")?;
        Ok(())
    }

    fn into_result(self) -> Option<Vec<ServerWideBackupConfiguration>> {
        self.result
    }
}

/// Gets a server-wide backup by name (C#'s `GetServerWideBackupConfigurationOperation`).
/// `None` if there is no such backup.
#[derive(Debug, Clone)]
pub struct GetServerWideBackupConfigurationOperation {
    name: String,
}

impl GetServerWideBackupConfigurationOperation {
    /// Port of `GetServerWideBackupConfigurationOperation(name)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl ServerOperation for GetServerWideBackupConfigurationOperation {
    type Command = GetServerWideBackupConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetServerWideBackupConfigurationCommand> {
        Ok(GetServerWideBackupConfigurationCommand {
            name: self.name.clone(),
            result: None,
        })
    }
}

/// `GET /admin/configuration/server-wide/tasks?type=Backup&name=…` (C#'s private
/// `GetServerWideBackupConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct GetServerWideBackupConfigurationCommand {
    name: String,
    result: Option<ServerWideBackupConfiguration>,
}

impl RavenCommand for GetServerWideBackupConfigurationCommand {
    type Result = Option<ServerWideBackupConfiguration>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(tasks_url(
            node,
            &OngoingTaskType::Backup,
            Some(&self.name),
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_single_task(response, "the server-wide backup")?;
        Ok(())
    }

    fn into_result(self) -> Option<ServerWideBackupConfiguration> {
        self.result
    }
}

/// Adds or updates a server-wide backup (C#'s `PutServerWideBackupConfigurationOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideBackupConfigurationOperation {
    configuration: ServerWideBackupConfiguration,
}

impl PutServerWideBackupConfigurationOperation {
    /// Port of `PutServerWideBackupConfigurationOperation(configuration)`.
    pub fn new(configuration: ServerWideBackupConfiguration) -> Self {
        Self { configuration }
    }
}

impl ServerOperation for PutServerWideBackupConfigurationOperation {
    type Command = PutServerWideBackupConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutServerWideBackupConfigurationCommand> {
        Ok(PutServerWideBackupConfigurationCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /admin/configuration/server-wide/backup` (C#'s private
/// `PutServerWideBackupConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct PutServerWideBackupConfigurationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<PutServerWideBackupConfigurationResponse>,
}

impl RavenCommand for PutServerWideBackupConfigurationCommand {
    type Result = PutServerWideBackupConfigurationResponse;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/admin/configuration/server-wide/backup",
            node.url
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the server-wide backup response")?);
        Ok(())
    }

    fn into_result(self) -> PutServerWideBackupConfigurationResponse {
        take_result(self.result, "PutServerWideBackupConfigurationCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_the_excluded_databases_before_the_backup_fields() {
        use crate::documents::operations::backups::{BackupConfiguration, BackupType};

        let mut task = PeriodicBackupConfiguration::new(
            "nightly",
            BackupConfiguration::local(BackupType::Backup, "/backups"),
        );
        task.task_id = 4;
        task.full_backup_frequency = Some("0 2 * * 0".into());
        let configuration = ServerWideBackupConfiguration::new(task).excluding(["Db1"]);
        assert_eq!(configuration.name.as_deref(), Some("nightly"));
        assert_eq!(configuration.task_id, 4);
        assert!(!configuration.disabled);
        assert!(configuration.is_excluded("db1"));
        let json = serde_json::to_string(&configuration).unwrap();
        assert!(
            json.starts_with(r#"{"ExcludedDatabases":["Db1"],"Name":"nightly","TaskId":4,"#),
            "{json}"
        );
        let read: ServerWideBackupConfiguration = serde_json::from_str(&json).unwrap();
        assert_eq!(read, configuration);
        assert_eq!(
            read.local_settings.as_ref().unwrap().folder_path.as_deref(),
            Some("/backups")
        );
    }
}
