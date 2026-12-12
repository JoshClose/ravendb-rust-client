//! Port of `Raven.Client/ServerWide/Operations/Configuration/DatabaseSettings.cs`,
//! `GetDatabaseSettingsOperation.cs` and `PutDatabaseSettingsOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::support::{ordered_map, parse_optional};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Port of `DatabaseSettings`: the configuration overrides of a database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseSettings {
    /// Port of `Settings`: configuration keys (`Indexing.MapBatchSize`, …) and their values.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub settings: HashMap<String, String>,
}

/// Gets the configuration overrides of a database (C#'s `GetDatabaseSettingsOperation`); send
/// it with `store.maintenance()`. `None` if the database doesn't exist.
#[derive(Debug, Clone)]
pub struct GetDatabaseSettingsOperation {
    database_name: String,
}

impl GetDatabaseSettingsOperation {
    /// Port of `GetDatabaseSettingsOperation(databaseName)`.
    pub fn new(database_name: impl Into<String>) -> Self {
        Self {
            database_name: database_name.into(),
        }
    }
}

impl MaintenanceOperation for GetDatabaseSettingsOperation {
    type Command = GetDatabaseSettingsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetDatabaseSettingsCommand> {
        Ok(GetDatabaseSettingsCommand {
            database_name: self.database_name.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{db}/admin/record` (C#'s private `GetDatabaseSettingsCommand`).
#[derive(Debug, Clone)]
pub struct GetDatabaseSettingsCommand {
    database_name: String,
    result: Option<DatabaseSettings>,
}

impl RavenCommand for GetDatabaseSettingsCommand {
    type Result = Option<DatabaseSettings>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/admin/record",
            node.url, self.database_name
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = parse_optional(response, "the database settings")?;
        Ok(())
    }

    fn into_result(self) -> Option<DatabaseSettings> {
        self.result
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(transparent)]
struct Settings(#[serde(with = "ordered_map")] Vec<(String, String)>);

/// Sets configuration overrides of a database (C#'s `PutDatabaseSettingsOperation`); send it
/// with `store.maintenance()`. The database must be reloaded (disabled and enabled) for most
/// settings to apply.
#[derive(Debug, Clone)]
pub struct PutDatabaseSettingsOperation {
    database_name: String,
    settings: Settings,
}

impl PutDatabaseSettingsOperation {
    /// Port of `PutDatabaseSettingsOperation(databaseName, configurationSettings)`. The
    /// settings are sent in the given order.
    pub fn new<I, K, V>(database_name: impl Into<String>, settings: I) -> Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<String>,
        V: Into<String>,
    {
        Self {
            database_name: database_name.into(),
            settings: Settings(
                settings
                    .into_iter()
                    .map(|(k, v)| (k.into(), v.into()))
                    .collect(),
            ),
        }
    }
}

impl MaintenanceOperation for PutDatabaseSettingsOperation {
    type Command = PutDatabaseSettingsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutDatabaseSettingsCommand> {
        Ok(PutDatabaseSettingsCommand {
            database_name: self.database_name.clone(),
            body: RequestBody::json(&self.settings)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `PUT /databases/{db}/admin/configuration/settings` (C#'s private
/// `PutDatabaseConfigurationSettingsCommand`).
#[derive(Debug, Clone)]
pub struct PutDatabaseSettingsCommand {
    database_name: String,
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for PutDatabaseSettingsCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/configuration/settings",
            node.url, self.database_name
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_settings_from_the_record() {
        let mut command = GetDatabaseSettingsOperation::new("db")
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(br#"{"DatabaseName":"db","Settings":{"Indexing.MapBatchSize":"128"},"Topology":null}"#),
                false,
            )
            .unwrap();
        let settings = command.into_result().unwrap();
        assert_eq!(settings.settings["Indexing.MapBatchSize"], "128");

        let mut command = GetDatabaseSettingsOperation::new("db")
            .get_command(&DocumentConventions::default())
            .unwrap();
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_none());
    }
}
