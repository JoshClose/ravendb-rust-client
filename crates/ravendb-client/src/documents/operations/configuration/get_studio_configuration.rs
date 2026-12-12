//! Port of `Raven.Client/Documents/Operations/Configuration/GetStudioConfigurationOperation.cs`
//! (internal in C#, so crate-private here).

use super::StudioConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// Reads a database's Studio configuration.
#[derive(Debug, Clone, Copy, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct GetStudioConfigurationOperation;

impl MaintenanceOperation for GetStudioConfigurationOperation {
    type Command = GetStudioConfigurationCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetStudioConfigurationCommand::default())
    }
}

/// `GET /databases/{database}/configuration/studio`.
#[derive(Debug, Clone, Default)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct GetStudioConfigurationCommand {
    result: Option<StudioConfiguration>,
}

impl RavenCommand for GetStudioConfigurationCommand {
    type Result = Option<StudioConfiguration>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/configuration/studio",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Ok(());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the studio configuration", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> Self::Result {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_response() {
        let mut command = GetStudioConfigurationOperation
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert_eq!(
            command
                .create_request(&ServerNode::new("http://a", "db"))
                .unwrap()
                .url,
            "http://a/databases/db/configuration/studio"
        );
        command
            .set_response(Some(br#"{"Environment":"Testing"}"#), false)
            .unwrap();
        assert_eq!(
            command.into_result().unwrap().environment,
            super::super::StudioEnvironment::Testing
        );
    }
}
