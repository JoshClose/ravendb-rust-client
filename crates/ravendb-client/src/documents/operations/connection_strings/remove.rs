//! Port of `Raven.Client/Documents/Operations/ConnectionStrings/RemoveConnectionStringOperation.cs`.

use super::{ConnectionString, ConnectionStringType};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::{Deserialize, Serialize};

/// Removes a connection string from the database, found by its name and type (C#'s
/// `RemoveConnectionStringOperation<T>`).
#[derive(Debug, Clone)]
pub struct RemoveConnectionStringOperation<C: ConnectionString> {
    connection_string: C,
}

impl<C: ConnectionString> RemoveConnectionStringOperation<C> {
    /// Port of `RemoveConnectionStringOperation(connectionString)`: only the name and the type
    /// of `connection_string` are sent.
    pub fn new(connection_string: C) -> Self {
        Self { connection_string }
    }
}

impl<C: ConnectionString> MaintenanceOperation for RemoveConnectionStringOperation<C> {
    type Command = RemoveConnectionStringCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        // C#'s Uri.EscapeDataString(null) throws.
        let Some(name) = self.connection_string.name() else {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'stringToEscape')",
            ));
        };
        Ok(RemoveConnectionStringCommand {
            name: name.to_owned(),
            connection_string_type: self.connection_string.connection_string_type(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `DELETE /databases/{database}/admin/connection-strings?connectionString=…&type=…` (C#'s
/// private `RemoveConnectionStringOperation<T>.RemoveConnectionStringCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct RemoveConnectionStringCommand {
    name: String,
    connection_string_type: ConnectionStringType,
    raft_unique_request_id: String,
    result: Option<RemoveConnectionStringResult>,
}

impl RavenCommand for RemoveConnectionStringCommand {
    type Result = RemoveConnectionStringResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/connection-strings?connectionString={}&type={}",
            node.url,
            node.database,
            escape_data_string(&self.name),
            self.connection_string_type
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the connection string result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> RemoveConnectionStringResult {
        take_result(self.result, "RemoveConnectionStringCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `RemoveConnectionStringResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct RemoveConnectionStringResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    pub raft_command_index: i64,
}
