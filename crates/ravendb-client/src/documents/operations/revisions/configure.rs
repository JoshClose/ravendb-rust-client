//! Port of `ConfigureRevisionsOperation.cs` (with `ConfigureRevisionsOperationResult`),
//! `ConfigureRevisionsBinCleanerOperation.cs` and `ConfigureRevisionsBinCleanerOperationResult.cs`
//! (`Raven.Client.Documents.Operations.Revisions`).

use super::{RevisionsBinConfiguration, RevisionsConfiguration};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::Deserialize;

/// Port of `ConfigureRevisionsOperation`: replaces the database's revisions configuration.
///
/// Send it with `store.maintenance().send(…)`. Saved through Raft.
#[derive(Debug, Clone)]
pub struct ConfigureRevisionsOperation {
    configuration: RevisionsConfiguration,
}

impl ConfigureRevisionsOperation {
    /// Port of `ConfigureRevisionsOperation(configuration)`.
    pub fn new(configuration: RevisionsConfiguration) -> Self {
        Self { configuration }
    }
}

/// Port of `ConfigureRevisionsOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ConfigureRevisionsOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    pub raft_command_index: Option<i64>,
}

/// Port of `ConfigureRevisionsBinCleanerOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ConfigureRevisionsBinCleanerOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    pub raft_command_index: Option<i64>,
}

impl MaintenanceOperation for ConfigureRevisionsOperation {
    type Command = ConfigureRevisionsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<ConfigureRevisionsCommand> {
        Ok(ConfigureRevisionsCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// Port of `ConfigureRevisionsCommand` (private in C#): `POST
/// /databases/{db}/admin/revisions/config`. A Raft command.
#[derive(Debug, Clone)]
pub struct ConfigureRevisionsCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureRevisionsOperationResult>,
}

/// Reads a Raft-index result, failing like C#'s `ThrowInvalidResponse` on a missing body.
fn read_result<T: for<'de> Deserialize<'de>>(response: Option<&[u8]>, what: &str) -> Result<T> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
}

impl RavenCommand for ConfigureRevisionsCommand {
    type Result = ConfigureRevisionsOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/revisions/config",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(response, "the configure revisions result")?);
        Ok(())
    }

    fn into_result(self) -> ConfigureRevisionsOperationResult {
        take_result(self.result, "ConfigureRevisionsCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `ConfigureRevisionsBinCleanerOperation`: configures the revisions bin cleaner.
///
/// Send it with `store.maintenance().send(…)`. Saved through Raft.
#[derive(Debug, Clone)]
pub struct ConfigureRevisionsBinCleanerOperation {
    configuration: RevisionsBinConfiguration,
}

impl ConfigureRevisionsBinCleanerOperation {
    /// Port of `ConfigureRevisionsBinCleanerOperation(configuration)`.
    pub fn new(configuration: RevisionsBinConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for ConfigureRevisionsBinCleanerOperation {
    type Command = ConfigureRevisionsBinCleanerCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigureRevisionsBinCleanerCommand> {
        Ok(ConfigureRevisionsBinCleanerCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// Port of `ConfigureRevisionsBinCleanerCommand` (private in C#): `POST
/// /databases/{db}/admin/revisions/bin-cleaner/config`. A Raft command.
#[derive(Debug, Clone)]
pub struct ConfigureRevisionsBinCleanerCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigureRevisionsBinCleanerOperationResult>,
}

impl RavenCommand for ConfigureRevisionsBinCleanerCommand {
    type Result = ConfigureRevisionsBinCleanerOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/revisions/bin-cleaner/config",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read_result(
            response,
            "the configure revisions bin cleaner result",
        )?);
        Ok(())
    }

    fn into_result(self) -> ConfigureRevisionsBinCleanerOperationResult {
        take_result(self.result, "ConfigureRevisionsBinCleanerCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::fixture_support::conventions;

    #[test]
    fn reads_the_raft_index() {
        let operation = ConfigureRevisionsOperation::new(RevisionsConfiguration::new());
        let mut command = operation.get_command(&conventions()).unwrap();
        command
            .set_response(Some(br#"{"RaftCommandIndex":12}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, Some(12));
        let mut command = operation.get_command(&conventions()).unwrap();
        assert!(matches!(
            command.set_response(None, false),
            Err(Error::InvalidData { .. })
        ));

        let operation =
            ConfigureRevisionsBinCleanerOperation::new(RevisionsBinConfiguration::new());
        let mut command = operation.get_command(&conventions()).unwrap();
        command
            .set_response(Some(br#"{"RaftCommandIndex":null}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, None);
        let mut command = operation.get_command(&conventions()).unwrap();
        assert!(command.set_response(None, false).is_err());
        // Each command gets its own Raft request id.
        assert_ne!(
            operation
                .get_command(&conventions())
                .unwrap()
                .raft_unique_request_id(),
            operation
                .get_command(&conventions())
                .unwrap()
                .raft_unique_request_id()
        );
    }
}
