//! Port of `Raven.Client/Documents/Operations/Integrations/PostgreSQL/ConfigurePostgreSqlOperation.cs`
//! and `ConfigurePostgreSqlOperationResult.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::operations::integrations::postgresql::PostgreSqlConfiguration;
use crate::util::RaftIdGenerator;
use serde::Deserialize;

/// Port of `ConfigurePostgreSqlOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConfigurePostgreSqlOperationResult {
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: Option<i64>,
}

/// Sets the PostgreSQL integration of the database (C#'s `ConfigurePostgreSqlOperation`);
/// send it with `store.maintenance()`. The server needs a license with the integration.
#[derive(Debug, Clone)]
pub struct ConfigurePostgreSqlOperation {
    configuration: PostgreSqlConfiguration,
}

impl ConfigurePostgreSqlOperation {
    /// Port of `ConfigurePostgreSqlOperation(configuration)`.
    pub fn new(configuration: PostgreSqlConfiguration) -> Self {
        Self { configuration }
    }
}

impl MaintenanceOperation for ConfigurePostgreSqlOperation {
    type Command = ConfigurePostgreSqlCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<ConfigurePostgreSqlCommand> {
        Ok(ConfigurePostgreSqlCommand {
            body: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `POST /databases/{db}/admin/integrations/postgresql/config` (C#'s private
/// `ConfigurePostgreSqlCommand`).
#[derive(Debug, Clone)]
pub struct ConfigurePostgreSqlCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<ConfigurePostgreSqlOperationResult>,
}

impl RavenCommand for ConfigurePostgreSqlCommand {
    type Result = ConfigurePostgreSqlOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/admin/integrations/postgresql/config",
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
                .map_err(|e| Error::deserialization("the PostgreSQL configuration result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> ConfigurePostgreSqlOperationResult {
        take_result(self.result, "ConfigurePostgreSqlCommand")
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
        let mut command = ConfigurePostgreSqlOperation::new(PostgreSqlConfiguration::default())
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert!(command.set_response(None, false).is_err());
        command
            .set_response(Some(br#"{"RaftCommandIndex":4}"#), false)
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, Some(4));
    }
}
