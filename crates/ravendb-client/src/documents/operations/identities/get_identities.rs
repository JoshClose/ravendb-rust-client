//! Port of `Raven.Client/Documents/Operations/Identities/GetIdentitiesOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use std::collections::HashMap;

/// Reads every identity of a database and its current value. Identity names end with the
/// conventions' identity separator (`users|`).
#[derive(Debug, Clone, Copy, Default)]
pub struct GetIdentitiesOperation;

impl GetIdentitiesOperation {
    /// Port of `GetIdentitiesOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetIdentitiesOperation {
    type Command = GetIdentitiesCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<GetIdentitiesCommand> {
        Ok(GetIdentitiesCommand { result: None })
    }
}

/// `GET /databases/{db}/debug/identities` (C#'s private `GetIdentitiesCommand`).
#[derive(Debug, Clone)]
pub struct GetIdentitiesCommand {
    result: Option<HashMap<String, i64>>,
}

impl RavenCommand for GetIdentitiesCommand {
    type Result = HashMap<String, i64>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/debug/identities",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the identities", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> HashMap<String, i64> {
        take_result(self.result, "GetIdentitiesCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_identities() {
        let mut command = GetIdentitiesOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/debug/identities"
        );
        assert!(command.is_read_request());
        command
            .set_response(
                Some(include_bytes!(
                    "../../../../tests/fixtures/commands/responses/identities.json"
                )),
                false,
            )
            .unwrap();
        assert_eq!(command.into_result()["users|"], 50);
    }
}
