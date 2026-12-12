//! Port of `Raven.Client.ServerWide.Operations.Migration`: `OfflineMigrationConfiguration.cs`
//! and `OfflineMigrationOperation.cs` (importing a RavenDB 3.x data directory through
//! `Raven.StorageExporter`).
//!
//! The server-side helpers (exporter command line, path checks) aren't ported.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::OperationIdResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::DatabaseRecord;
use crate::server_wide::operations::ServerOperation;
use crate::server_wide::support::parse;
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `OfflineMigrationConfiguration`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OfflineMigrationConfiguration {
    /// Port of `DataDirectory`: the 3.x data directory, on the server.
    #[serde(default)]
    pub data_directory: Option<String>,
    /// Port of `OutputFilePath`: where the exporter writes the dump (a temporary file if
    /// missing).
    #[serde(default)]
    pub output_file_path: Option<String>,
    /// Port of `DataExporterFullPath`: the path of `Raven.StorageExporter.exe`, on the server.
    #[serde(default)]
    pub data_exporter_full_path: Option<String>,
    /// Port of `BatchSize`.
    #[serde(default)]
    pub batch_size: Option<i32>,
    /// Port of `IsRavenFs`: the directory is a RavenFS file system.
    #[serde(default)]
    pub is_raven_fs: bool,
    /// Port of `IsCompressed`: the database uses the compression bundle.
    #[serde(default)]
    pub is_compressed: bool,
    /// Port of `JournalsPath`.
    #[serde(default)]
    pub journals_path: Option<String>,
    /// Port of `LogFileSize`.
    #[serde(default)]
    pub log_file_size: Option<i32>,
    /// Port of `MaxVerPages`.
    #[serde(default)]
    pub max_ver_pages: Option<i32>,
    /// Port of `EncryptionKey`.
    #[serde(default)]
    pub encryption_key: Option<String>,
    /// Port of `EncryptionAlgorithm`.
    #[serde(default)]
    pub encryption_algorithm: Option<String>,
    /// Port of `EncryptionKeyBitsSize`.
    #[serde(default)]
    pub encryption_key_bits_size: Option<i32>,
    /// Port of `Timeout`.
    #[serde(default, with = "crate::serde::time_span::option")]
    pub timeout: Option<Duration>,
    /// Port of `DatabaseRecord`: the database to create.
    #[serde(default)]
    pub database_record: Option<DatabaseRecord>,
}

impl OfflineMigrationConfiguration {
    /// Port of `OfflineMigrationConfiguration(dataDirectory, dataExporterFullPath,
    /// databaseRecord)`.
    pub fn new(
        data_directory: impl Into<String>,
        data_exporter_full_path: impl Into<String>,
        database_record: impl Into<DatabaseRecord>,
    ) -> Self {
        Self {
            data_directory: Some(data_directory.into()),
            output_file_path: None,
            data_exporter_full_path: Some(data_exporter_full_path.into()),
            batch_size: None,
            is_raven_fs: false,
            is_compressed: false,
            journals_path: None,
            log_file_size: None,
            max_ver_pages: None,
            encryption_key: None,
            encryption_algorithm: None,
            encryption_key_bits_size: None,
            timeout: None,
            database_record: Some(database_record.into()),
        }
    }

    /// Port of the internal `Validate` (the server runs it): the directories and the record's
    /// name must be set.
    pub fn validate(&self) -> Result<()> {
        let blank = |value: &Option<String>| value.as_deref().is_none_or(|v| v.trim().is_empty());
        if blank(&self.data_directory) {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'DataDirectory')",
            ));
        }
        if blank(&self.data_exporter_full_path) {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'DataExporterFullPath')",
            ));
        }
        let Some(record) = &self.database_record else {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'DatabaseRecord')",
            ));
        };
        if record.database_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'DatabaseName')",
            ));
        }
        Ok(())
    }
}

/// Starts an offline migration on the server (C#'s `OfflineMigrationOperation`); send it with
/// `start` to wait for it.
#[derive(Debug, Clone)]
pub struct OfflineMigrationOperation {
    configuration: OfflineMigrationConfiguration,
}

impl OfflineMigrationOperation {
    /// Port of `OfflineMigrationOperation(configuration)`.
    pub fn new(configuration: OfflineMigrationConfiguration) -> Self {
        Self { configuration }
    }
}

impl ServerOperation for OfflineMigrationOperation {
    type Command = OfflineMigrationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<OfflineMigrationCommand> {
        Ok(OfflineMigrationCommand {
            body: RequestBody::json(&self.configuration)?,
            result: None,
        })
    }
}

/// `POST /admin/migrate/offline` (C#'s private `OfflineMigrationCommand`).
#[derive(Debug, Clone)]
pub struct OfflineMigrationCommand {
    body: RequestBody,
    result: Option<OperationIdResult>,
}

impl RavenCommand for OfflineMigrationCommand {
    type Result = OperationIdResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::post(format!("{}/admin/migrate/offline", node.url))
                .with_body(self.body.clone()),
        )
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the operation id")?);
        Ok(())
    }

    fn into_result(self) -> OperationIdResult {
        take_result(self.result, "OfflineMigrationCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates() {
        let configuration =
            OfflineMigrationConfiguration::new("/data", "/tools", DatabaseRecord::new("db"));
        assert!(configuration.validate().is_ok());
        let mut missing = configuration.clone();
        missing.data_directory = Some(" ".into());
        assert!(missing.validate().is_err());
        let mut unnamed = configuration.clone();
        unnamed.database_record = Some(DatabaseRecord::new(""));
        assert!(unnamed.validate().is_err());
        unnamed.database_record = None;
        assert!(unnamed.validate().is_err());
    }
}
