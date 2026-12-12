//! Port of
//! `Raven.Client/ServerWide/Operations/Configuration/ServerWideBackupConfiguration.cs`,
//! `GetServerWideBackupConfigurationOperation.cs`,
//! `GetServerWideBackupConfigurationsOperation.cs` and
//! `PutServerWideBackupConfigurationOperation.cs` (with
//! `PutServerWideBackupConfigurationResponse`).
//!
//! Partial: `ServerWideBackupConfiguration` derives from `PeriodicBackupConfiguration`, which
//! is ported with the backup tasks (Phase 7). Until then the inherited fields are kept as a
//! JSON object ([`ServerWideBackupConfiguration::configuration`]); build it from any
//! serializable value with PascalCase fields.

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::operations::ongoing_tasks::{
    OngoingTaskType, ServerWideTaskResponse, is_excluded, parse_single_task, parse_tasks, tasks_url,
};
use crate::server_wide::support::parse;
use crate::util::RaftIdGenerator;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

/// Port of `PutServerWideBackupConfigurationResponse`.
pub type PutServerWideBackupConfigurationResponse = ServerWideTaskResponse;

/// Port of `ServerWideBackupConfiguration`: a periodic backup defined for every database of
/// the server (but the excluded ones).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ServerWideBackupConfiguration {
    /// Port of `ExcludedDatabases`: databases that don't get the backup.
    #[serde(default)]
    pub excluded_databases: Option<Vec<String>>,
    /// The fields of `PeriodicBackupConfiguration` (`Name`, `TaskId`, `FullBackupFrequency`,
    /// `LocalSettings`, …) as JSON, until that type is ported.
    #[serde(flatten)]
    pub configuration: Map<String, Value>,
}

impl ServerWideBackupConfiguration {
    /// A server-wide backup from a `PeriodicBackupConfiguration`: any value that serializes
    /// to a JSON object with its PascalCase fields.
    pub fn new<C: Serialize + ?Sized>(configuration: &C) -> Result<Self> {
        let value = serde_json::to_value(configuration)
            .map_err(|e| Error::serialization("the backup configuration", e))?;
        let Value::Object(mut configuration) = value else {
            return Err(Error::invalid_argument(
                "The backup configuration must serialize to a JSON object",
            ));
        };
        let excluded_databases = match configuration.remove("ExcludedDatabases") {
            None | Some(Value::Null) => None,
            Some(value) => Some(
                serde_json::from_value(value)
                    .map_err(|e| Error::deserialization("ExcludedDatabases", e))?,
            ),
        };
        Ok(Self {
            excluded_databases,
            configuration,
        })
    }

    /// The `PeriodicBackupConfiguration` fields read as `C`.
    pub fn configuration_as<C: DeserializeOwned>(&self) -> Result<C> {
        serde_json::from_value(Value::Object(self.configuration.clone()))
            .map_err(|e| Error::deserialization("the backup configuration", e))
    }

    /// The `Name` field: the task name (the server prefixes it with `Server Wide Backup`).
    pub fn name(&self) -> Option<&str> {
        self.configuration.get("Name").and_then(Value::as_str)
    }

    /// The `TaskId` field.
    pub fn task_id(&self) -> i64 {
        self.configuration
            .get("TaskId")
            .and_then(Value::as_i64)
            .unwrap_or_default()
    }

    /// The `Disabled` field.
    pub fn disabled(&self) -> bool {
        self.configuration
            .get("Disabled")
            .and_then(Value::as_bool)
            .unwrap_or_default()
    }

    /// Port of `ServerWideExtensions.IsExcluded`: whether the database doesn't get the backup
    /// (case-insensitive).
    pub fn is_excluded(&self, database_name: &str) -> bool {
        is_excluded(self.excluded_databases.as_deref(), database_name)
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
    fn keeps_the_backup_fields() {
        let configuration = ServerWideBackupConfiguration::new(&serde_json::json!({
            "Name": "nightly",
            "TaskId": 4,
            "FullBackupFrequency": "0 2 * * 0",
            "ExcludedDatabases": ["Db1"],
        }))
        .unwrap();
        assert_eq!(configuration.name(), Some("nightly"));
        assert_eq!(configuration.task_id(), 4);
        assert!(!configuration.disabled());
        assert!(configuration.is_excluded("db1"));
        let json = serde_json::to_value(&configuration).unwrap();
        assert_eq!(json["ExcludedDatabases"], serde_json::json!(["Db1"]));
        assert_eq!(json["FullBackupFrequency"], "0 2 * * 0");
        let read: ServerWideBackupConfiguration = serde_json::from_value(json).unwrap();
        assert_eq!(read, configuration);
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Frequency {
            full_backup_frequency: String,
        }
        let frequency: Frequency = read.configuration_as().unwrap();
        assert_eq!(frequency.full_backup_frequency, "0 2 * * 0");
        assert!(ServerWideBackupConfiguration::new(&5).is_err());
    }
}
