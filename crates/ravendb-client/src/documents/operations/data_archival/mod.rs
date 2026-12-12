//! Port of `Raven.Client.Documents.Operations.DataArchival`: archiving documents whose `@archive-at` time has passed.
//!
//! | C# | Rust |
//! |---|---|
//! | `DataArchivalConfiguration` | [`DataArchivalConfiguration`] |
//! | `ConfigureDataArchivalOperation` (`ConfigureDataArchivalCommand`) | [`ConfigureDataArchivalOperation`] ([`ConfigureDataArchivalCommand`]) |
//! | `ConfigureDataArchivalOperationResult` | [`ConfigureDataArchivalOperationResult`] |

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `DataArchivalConfiguration`: whether and how often the server archives documents whose `@archive-at`
/// metadata time has passed.
///
/// Sent with [`ConfigureDataArchivalOperation`]; read it back from
/// [`DatabaseRecord::data_archival`](crate::server_wide::DatabaseRecord::data_archival) with
/// `serde_json::from_value`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DataArchivalConfiguration {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `ArchiveFrequencyInSec`: how often, in seconds, documents are archived (the server's default when `None`).
    #[serde(default)]
    pub archive_frequency_in_sec: Option<i64>,
    /// Port of `MaxItemsToProcess`: the most documents handled per run (the server's default
    /// when `None`).
    #[serde(default)]
    pub max_items_to_process: Option<i64>,
}

impl DataArchivalConfiguration {
    /// An enabled configuration with the server's default frequency and batch size.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`disabled`](Self::disabled).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets [`archive_frequency_in_sec`](Self::archive_frequency_in_sec).
    pub fn archive_frequency_in_sec(mut self, seconds: i64) -> Self {
        self.archive_frequency_in_sec = Some(seconds);
        self
    }

    /// Sets [`max_items_to_process`](Self::max_items_to_process).
    pub fn max_items_to_process(mut self, max_items: i64) -> Self {
        self.max_items_to_process = Some(max_items);
        self
    }
}

/// Port of `ConfigureDataArchivalOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureDataArchivalOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change, to wait for it on other
    /// nodes.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Enables, disables or tunes the archiving of documents with an `@archive-at` metadata
/// time in the past.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::data_archival::{DataArchivalConfiguration, ConfigureDataArchivalOperation};
///
/// let configuration = DataArchivalConfiguration::new().archive_frequency_in_sec(60);
/// store
///     .maintenance()
///     .send(ConfigureDataArchivalOperation::new(configuration))
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct ConfigureDataArchivalOperation {
    configuration: DataArchivalConfiguration,
}

impl ConfigureDataArchivalOperation {
    /// Port of `ConfigureDataArchivalOperation(configuration)`.
    pub fn new(configuration: DataArchivalConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for ConfigureDataArchivalOperation {
    type Command = ConfigureDataArchivalCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureDataArchivalCommand> {
        ConfigureDataArchivalCommand::new(&self.configuration)
    }
}

/// `POST /databases/{db}/admin/data-archival/config` (Raft): the command of [`ConfigureDataArchivalOperation`].
#[derive(Debug, Clone)]
pub struct ConfigureDataArchivalCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureDataArchivalOperationResult>,
}

impl ConfigureDataArchivalCommand {
    /// A command storing `configuration`.
    pub fn new(configuration: &DataArchivalConfiguration) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for ConfigureDataArchivalCommand {
    type Result = ConfigureDataArchivalOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/data-archival/config",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the data archival result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ConfigureDataArchivalOperationResult {
        take_result(self.result, "ConfigureDataArchivalCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_result_and_the_configuration() {
        let mut command =
            ConfigureDataArchivalCommand::new(&DataArchivalConfiguration::new()).unwrap();
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(Some(br#"{"RaftCommandIndex":12}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, Some(12));
        let configuration: DataArchivalConfiguration =
            serde_json::from_str(r#"{"Disabled":true,"ArchiveFrequencyInSec":5}"#).unwrap();
        assert_eq!(
            configuration,
            DataArchivalConfiguration::new()
                .disabled(true)
                .archive_frequency_in_sec(5)
        );
    }
}
