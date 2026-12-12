//! Port of `Raven.Client/Documents/Operations/ETL/AddEtlOperation.cs` (with
//! `AddEtlOperationResult`).

use super::EtlConfiguration;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::{Deserialize, Serialize};

/// Adds an ETL task to the database (C#'s `AddEtlOperation<T>`). Its connection string must
/// exist already (see
/// [`PutConnectionStringOperation`](crate::documents::operations::connection_strings::PutConnectionStringOperation)).
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::etl::{
///     AddEtlOperation, RavenEtlConfiguration, Transformation,
/// };
///
/// let etl = RavenEtlConfiguration::new(
///     "users-to-reporting",
///     "to-reporting",
///     [Transformation::new("users", "loadToUsers(this);", ["Users"])],
/// );
/// let result = store.maintenance().send(AddEtlOperation::new(etl)).await?;
/// println!("task {}", result.task_id);
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct AddEtlOperation<C: EtlConfiguration> {
    configuration: C,
}

impl<C: EtlConfiguration> AddEtlOperation<C> {
    /// Port of `AddEtlOperation(configuration)`.
    pub fn new(configuration: C) -> Self {
        Self { configuration }
    }
}

impl<C: EtlConfiguration> MaintenanceOperation for AddEtlOperation<C> {
    type Command = AddEtlCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(AddEtlCommand {
            configuration: RequestBody::json(&self.configuration)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

/// `PUT /databases/{database}/admin/etl` (C#'s private `AddEtlOperation<T>.AddEtlCommand`, a
/// Raft command).
#[derive(Debug, Clone)]
pub struct AddEtlCommand {
    configuration: RequestBody,
    raft_unique_request_id: String,
    result: Option<AddEtlOperationResult>,
}

impl RavenCommand for AddEtlCommand {
    type Result = AddEtlOperationResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/etl",
            node.url, node.database
        ))
        .with_body(self.configuration.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the ETL result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> AddEtlOperationResult {
        take_result(self.result, "AddEtlCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Port of `AddEtlOperationResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct AddEtlOperationResult {
    /// Port of `RaftCommandIndex`: the Raft index of the change.
    pub raft_command_index: i64,
    /// Port of `TaskId`: the id of the new task.
    pub task_id: i64,
}
