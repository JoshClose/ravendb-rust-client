//! Port of `Raven.Client/Documents/Operations/ConnectionStrings/PutConnectionStringOperation.cs`.

use super::ConnectionString;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Adds a connection string to the database, or replaces the one with the same name and type
/// (C#'s `PutConnectionStringOperation<T>`).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::connection_strings::PutConnectionStringOperation;
/// use ravendb_client::documents::operations::etl::RavenConnectionString;
///
/// let connection_string =
///     RavenConnectionString::new("to-reporting", "Reporting", ["http://reporting:8080"]);
/// store
///     .maintenance()
///     .send(PutConnectionStringOperation::new(connection_string))
///     .await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct PutConnectionStringOperation<C: ConnectionString> {
    connection_string: C,
}

impl<C: ConnectionString> PutConnectionStringOperation<C> {
    /// Port of `PutConnectionStringOperation(connectionString)`.
    pub fn new(connection_string: C) -> Self {
        Self { connection_string }
    }
}

impl<C: ConnectionString> MaintenanceOperation for PutConnectionStringOperation<C> {
    type Command = PutConnectionStringCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(PutConnectionStringCommand {
            body: RequestBody::json(&self.connection_string)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /databases/{database}/admin/connection-strings` (C#'s private
/// `PutConnectionStringOperation<T>.PutConnectionStringCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct PutConnectionStringCommand {
    body: RequestBody,
    raft_unique_request_id: String,
    result: Option<PutConnectionStringResult>,
}

impl RavenCommand for PutConnectionStringCommand {
    type Result = PutConnectionStringResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/connection-strings",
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
                .map_err(|e| Error::deserialization("the connection string result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> PutConnectionStringResult {
        take_result(self.result, "PutConnectionStringCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `PutConnectionStringResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct PutConnectionStringResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    pub raft_command_index: i64,
}
