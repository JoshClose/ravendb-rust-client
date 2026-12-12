//! Port of `Raven.Client.Documents.Operations.Expiration`: deleting documents whose `@expires` time has passed.
//!
//! | C# | Rust |
//! |---|---|
//! | `ExpirationConfiguration` | [`ExpirationConfiguration`] |
//! | `ConfigureExpirationOperation` (`ConfigureExpirationCommand`) | [`ConfigureExpirationOperation`] ([`ConfigureExpirationCommand`]) |
//! | `ConfigureExpirationOperationResult` | [`ConfigureExpirationOperationResult`] |

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Port of `ExpirationConfiguration`: whether and how often the server deletes documents whose `@expires` metadata
/// time has passed.
///
/// Sent with [`ConfigureExpirationOperation`]; read it back from
/// [`DatabaseRecord::expiration`](crate::server_wide::DatabaseRecord::expiration) with
/// `serde_json::from_value`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ExpirationConfiguration {
    /// Port of `Disabled`.
    #[serde(default)]
    pub disabled: bool,
    /// Port of `DeleteFrequencyInSec`: how often, in seconds, expired documents are deleted (the server's default when `None`).
    #[serde(default)]
    pub delete_frequency_in_sec: Option<i64>,
    /// Port of `MaxItemsToProcess`: the most documents handled per run (the server's default
    /// when `None`).
    #[serde(default)]
    pub max_items_to_process: Option<i64>,
}

impl ExpirationConfiguration {
    /// An enabled configuration with the server's default frequency and batch size.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`disabled`](Self::disabled).
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Sets [`delete_frequency_in_sec`](Self::delete_frequency_in_sec).
    pub fn delete_frequency_in_sec(mut self, seconds: i64) -> Self {
        self.delete_frequency_in_sec = Some(seconds);
        self
    }

    /// Sets [`max_items_to_process`](Self::max_items_to_process).
    pub fn max_items_to_process(mut self, max_items: i64) -> Self {
        self.max_items_to_process = Some(max_items);
        self
    }
}

/// Port of `ConfigureExpirationOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureExpirationOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change, to wait for it on other
    /// nodes.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Enables, disables or tunes the deletion of expired documents (documents with an
/// `@expires` metadata time in the past).
///
/// ```no_run
/// # async fn example(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::expiration::{ExpirationConfiguration, ConfigureExpirationOperation};
///
/// let configuration = ExpirationConfiguration::new().delete_frequency_in_sec(60);
/// store
///     .maintenance()
///     .send(ConfigureExpirationOperation::new(configuration))
///     .await?;
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone)]
pub struct ConfigureExpirationOperation {
    configuration: ExpirationConfiguration,
}

impl ConfigureExpirationOperation {
    /// Port of `ConfigureExpirationOperation(configuration)`.
    pub fn new(configuration: ExpirationConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for ConfigureExpirationOperation {
    type Command = ConfigureExpirationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureExpirationCommand> {
        ConfigureExpirationCommand::new(&self.configuration)
    }
}

/// `POST /databases/{db}/admin/expiration/config` (Raft): the command of [`ConfigureExpirationOperation`].
#[derive(Debug, Clone)]
pub struct ConfigureExpirationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureExpirationOperationResult>,
}

impl ConfigureExpirationCommand {
    /// A command storing `configuration`.
    pub fn new(configuration: &ExpirationConfiguration) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for ConfigureExpirationCommand {
    type Result = ConfigureExpirationOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/expiration/config",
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
                .map_err(|e| Error::deserialization("the expiration result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ConfigureExpirationOperationResult {
        take_result(self.result, "ConfigureExpirationCommand")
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
        let mut command = ConfigureExpirationCommand::new(&ExpirationConfiguration::new()).unwrap();
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(Some(br#"{"RaftCommandIndex":12}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, Some(12));
        let configuration: ExpirationConfiguration =
            serde_json::from_str(r#"{"Disabled":true,"DeleteFrequencyInSec":5}"#).unwrap();
        assert_eq!(
            configuration,
            ExpirationConfiguration::new()
                .disabled(true)
                .delete_frequency_in_sec(5)
        );
    }
}
