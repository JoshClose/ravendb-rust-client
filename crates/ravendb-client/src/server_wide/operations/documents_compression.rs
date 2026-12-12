//! Port of `Raven.Client.ServerWide.Operations.DocumentsCompression`:
//! `UpdateDocumentsCompressionConfigurationOperation.cs` and
//! `DocumentCompressionConfigurationResult.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::DocumentsCompressionConfiguration;
use crate::server_wide::support::parse;
use crate::util::RaftIdGenerator;
use serde::Deserialize;

/// Port of `DocumentCompressionConfigurationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DocumentCompressionConfigurationResult {
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Sets which collections (and whether revisions) of the database are compressed (C#'s
/// `UpdateDocumentsCompressionConfigurationOperation`); send it with `store.maintenance()`.
#[derive(Debug, Clone)]
pub struct UpdateDocumentsCompressionConfigurationOperation {
    configuration: DocumentsCompressionConfiguration,
}

impl UpdateDocumentsCompressionConfigurationOperation {
    /// Port of `UpdateDocumentsCompressionConfigurationOperation(configuration)`.
    pub fn new(configuration: DocumentsCompressionConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for UpdateDocumentsCompressionConfigurationOperation {
    type Command = UpdateDocumentsCompressionConfigurationCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<UpdateDocumentsCompressionConfigurationCommand> {
        Ok(UpdateDocumentsCompressionConfigurationCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{db}/admin/documents-compression/config` (C#'s private
/// `UpdateDocumentCompressionConfigurationCommand`).
#[derive(Debug, Clone)]
pub struct UpdateDocumentsCompressionConfigurationCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<DocumentCompressionConfigurationResult>,
}

impl RavenCommand for UpdateDocumentsCompressionConfigurationCommand {
    type Result = DocumentCompressionConfigurationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/documents-compression/config",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the documents compression result")?);
        Ok(())
    }

    fn into_result(self) -> DocumentCompressionConfigurationResult {
        take_result(
            self.result,
            "UpdateDocumentsCompressionConfigurationCommand",
        )
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_result() {
        let mut command = UpdateDocumentsCompressionConfigurationOperation::new(
            DocumentsCompressionConfiguration::new(false, ["Users"]),
        )
        .get_command(&DocumentConventions::default())
        .unwrap();
        command
            .set_response(Some(br#"{"RaftCommandIndex":12}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, Some(12));
    }
}
