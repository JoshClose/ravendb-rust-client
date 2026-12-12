//! Port of `Raven.Client.Documents.Operations.Refresh`: refreshing documents whose `@refresh` time has passed.
//!
//! | C# | Rust |
//! |---|---|
//! | `RefreshConfiguration` | [`RefreshConfiguration`] |
//! | `ConfigureRefreshOperation` (`ConfigureRefreshCommand`) | [`ConfigureRefreshOperation`] ([`ConfigureRefreshCommand`]) |
//! | `ConfigureRefreshOperationResult` | [`ConfigureRefreshOperationResult`] |

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `RefreshConfiguration`: whether and how often the server refreshes documents whose `@refresh` metadata
/// time has passed (it removes `@refresh`, which updates the document and triggers
/// subscriptions, ETL and replication).
///
/// Sent with [`ConfigureRefreshOperation`]; read it back from
/// [`DatabaseRecord::refresh`](crate::server_wide::DatabaseRecord::refresh) with
/// `serde_json::from_value`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RefreshConfiguration {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `RefreshFrequencyInSec`: how often, in seconds, documents are refreshed (the server's default when `None`).
    #[serde(default)]
    pub refresh_frequency_in_sec: Option<i64>,
    /// Port of `MaxItemsToProcess`: the most documents handled per run (the server's default
    /// when `None`).
    #[serde(default)]
    pub max_items_to_process: Option<i64>,
}

impl RefreshConfiguration {
    /// An enabled configuration with the server's default frequency and batch size.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`disabled`](Self::disabled).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets [`refresh_frequency_in_sec`](Self::refresh_frequency_in_sec).
    pub fn refresh_frequency_in_sec(mut self, seconds: i64) -> Self {
        self.refresh_frequency_in_sec = Some(seconds);
        self
    }

    /// Sets [`max_items_to_process`](Self::max_items_to_process).
    pub fn max_items_to_process(mut self, max_items: i64) -> Self {
        self.max_items_to_process = Some(max_items);
        self
    }
}

/// Port of `ConfigureRefreshOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureRefreshOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change, to wait for it on other
    /// nodes.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Enables, disables or tunes the refresh of documents with an `@refresh` metadata time in
/// the past.
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::refresh::{RefreshConfiguration, ConfigureRefreshOperation};
///
/// let configuration = RefreshConfiguration::new().refresh_frequency_in_sec(60);
/// store
///     .maintenance()
///     .send(ConfigureRefreshOperation::new(configuration))
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct ConfigureRefreshOperation {
    configuration: RefreshConfiguration,
}

impl ConfigureRefreshOperation {
    /// Port of `ConfigureRefreshOperation(configuration)`.
    pub fn new(configuration: RefreshConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for ConfigureRefreshOperation {
    type Command = ConfigureRefreshCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<ConfigureRefreshCommand> {
        ConfigureRefreshCommand::new(&self.configuration)
    }
}

/// `POST /databases/{db}/admin/refresh/config` (Raft): the command of [`ConfigureRefreshOperation`].
#[derive(Debug, Clone)]
pub struct ConfigureRefreshCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureRefreshOperationResult>,
}

impl ConfigureRefreshCommand {
    /// A command storing `configuration`.
    pub fn new(configuration: &RefreshConfiguration) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for ConfigureRefreshCommand {
    type Result = ConfigureRefreshOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/refresh/config",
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
                .map_err(|e| Error::deserialization("the refresh result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ConfigureRefreshOperationResult {
        take_result(self.result, "ConfigureRefreshCommand")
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
        let mut command = ConfigureRefreshCommand::new(&RefreshConfiguration::new()).unwrap();
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(Some(br#"{"RaftCommandIndex":12}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, Some(12));
        let configuration: RefreshConfiguration =
            serde_json::from_str(r#"{"Disabled":true,"RefreshFrequencyInSec":5}"#).unwrap();
        assert_eq!(
            configuration,
            RefreshConfiguration::new()
                .disabled(true)
                .refresh_frequency_in_sec(5)
        );
    }
}
