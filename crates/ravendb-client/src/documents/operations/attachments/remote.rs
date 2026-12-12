//! Port of `Raven.Client.Documents.Operations.Attachments.Remote`: configure where a
//! database uploads attachment content.
//!
//! | C# | Rust |
//! |---|---|
//! | `ConfigureRemoteAttachmentsOperation` | [`ConfigureRemoteAttachmentsOperation`], [`ConfigureRemoteAttachmentsCommand`] |
//! | `ConfigureRemoteAttachmentsOperationResult` | [`ConfigureRemoteAttachmentsOperationResult`] |
//! | `GetRemoteAttachmentsConfigurationOperation` | [`GetRemoteAttachmentsConfigurationOperation`], [`GetRemoteAttachmentsConfigurationCommand`] |
//!
//! The configuration types are in
//! [`documents::attachments`](crate::documents::attachments), as in C#.

use crate::documents::attachments::RemoteAttachmentsConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::Deserialize;

/// Port of `ConfigureRemoteAttachmentsOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigureRemoteAttachmentsOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Stores the remote-attachments configuration of a database, replacing the current one.
///
/// [`new`](Self::new) checks the configuration as C# does: positive frequency, batch size
/// and concurrency, and exactly one of S3 or Azure per destination.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::attachments::{
///     RemoteAttachmentsConfiguration, RemoteAttachmentsDestinationConfiguration,
///     RemoteAttachmentsS3Settings,
/// };
/// use ravendb_client::documents::operations::attachments::remote::ConfigureRemoteAttachmentsOperation;
///
/// let s3 = RemoteAttachmentsS3Settings::new("attachments")
///     .credentials("access-key", "secret-key")
///     .region("us-east-1");
/// let configuration = RemoteAttachmentsConfiguration::new()
///     .with_destination("S3", RemoteAttachmentsDestinationConfiguration::s3(s3));
/// store
///     .maintenance()
///     .send(ConfigureRemoteAttachmentsOperation::new(configuration)?)
///     .await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct ConfigureRemoteAttachmentsOperation {
    configuration: RemoteAttachmentsConfiguration,
}

impl ConfigureRemoteAttachmentsOperation {
    /// Port of `ConfigureRemoteAttachmentsOperation(configuration)`. Fails with
    /// [`Error::InvalidOperation`] when the configuration is invalid (C#'s
    /// `AssertConfiguration`).
    pub fn new(configuration: RemoteAttachmentsConfiguration) -> Result<Self> {
        configuration.assert_configuration(None)?;
        Ok(Self { configuration })
    }
}

impl MaintenanceOperation for ConfigureRemoteAttachmentsOperation {
    type Command = ConfigureRemoteAttachmentsCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureRemoteAttachmentsCommand> {
        ConfigureRemoteAttachmentsCommand::new(&self.configuration)
    }
}

/// `PUT /databases/{db}/admin/attachments/remote/config` (Raft): the command of
/// [`ConfigureRemoteAttachmentsOperation`].
#[derive(Debug, Clone)]
pub struct ConfigureRemoteAttachmentsCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureRemoteAttachmentsOperationResult>,
}

impl ConfigureRemoteAttachmentsCommand {
    /// A command storing `configuration`.
    pub fn new(configuration: &RemoteAttachmentsConfiguration) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for ConfigureRemoteAttachmentsCommand {
    type Result = ConfigureRemoteAttachmentsOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/attachments/remote/config",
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
                .map_err(|e| Error::deserialization("the remote attachments result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ConfigureRemoteAttachmentsOperationResult {
        take_result(self.result, "ConfigureRemoteAttachmentsCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Reads the remote-attachments configuration of a database; `None` when there is none.
#[derive(Debug, Clone, Default)]
pub struct GetRemoteAttachmentsConfigurationOperation;

impl GetRemoteAttachmentsConfigurationOperation {
    /// Port of `GetRemoteAttachmentsConfigurationOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetRemoteAttachmentsConfigurationOperation {
    type Command = GetRemoteAttachmentsConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<GetRemoteAttachmentsConfigurationCommand> {
        Ok(GetRemoteAttachmentsConfigurationCommand::new())
    }
}

/// `GET /databases/{db}/admin/attachments/remote/config`: the command of
/// [`GetRemoteAttachmentsConfigurationOperation`].
#[derive(Debug, Clone, Default)]
pub struct GetRemoteAttachmentsConfigurationCommand {
    result: Option<RemoteAttachmentsConfiguration>,
}

impl GetRemoteAttachmentsConfigurationCommand {
    /// A new command.
    pub fn new() -> Self {
        Self::default()
    }
}

impl RavenCommand for GetRemoteAttachmentsConfigurationCommand {
    type Result = Option<RemoteAttachmentsConfiguration>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/admin/attachments/remote/config",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Ok(());
        };
        self.result = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the remote attachments configuration", e))?;
        Ok(())
    }

    fn into_result(self) -> Option<RemoteAttachmentsConfiguration> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configure_reads_the_raft_index_and_needs_a_response() {
        let mut command =
            ConfigureRemoteAttachmentsCommand::new(&RemoteAttachmentsConfiguration::new()).unwrap();
        assert!(command.raft_unique_request_id().is_some());
        assert!(matches!(
            command.clone().set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
        command
            .set_response(Some(br#"{"RaftCommandIndex":12}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, Some(12));
    }

    #[test]
    fn get_returns_none_without_a_configuration() {
        let mut command = GetRemoteAttachmentsConfigurationCommand::new();
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_none());

        let mut command = GetRemoteAttachmentsConfigurationCommand::new();
        command.set_response(Some(b"null"), false).unwrap();
        assert!(command.into_result().is_none());

        let mut command = GetRemoteAttachmentsConfigurationCommand::new();
        command
            .set_response(
                Some(br#"{"Destinations":{},"CheckFrequencyInSec":60,"Disabled":false}"#),
                false,
            )
            .unwrap();
        assert_eq!(
            command.into_result().unwrap().check_frequency_in_sec,
            Some(60)
        );
    }
}
