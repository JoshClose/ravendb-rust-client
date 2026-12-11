//! Port of `Raven.Client/ServerWide/Operations/DeleteDatabasesOperation.cs` and
//! `DeleteDatabaseResult.cs` (with the shard-name helpers of `Util/ClientShardHelper.cs` it
//! uses).

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::{RaftIdGenerator, ResourceNameValidator};
use serde::{Deserialize, Serialize};
use std::time::Duration;

/// Port of `DeleteDatabaseResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DeleteDatabaseResult {
    /// The Raft index of the delete command; wait for it to be applied to be sure the
    /// database is gone.
    #[serde(default)]
    pub raft_command_index: i64,
    /// Databases still being deleted.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub pending_deletes: Vec<String>,
}

/// Port of `DeleteDatabasesOperation.Parameters`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DeleteDatabasesParameters {
    /// The databases to delete.
    pub database_names: Vec<String>,
    /// Also delete the data on disk.
    pub hard_delete: bool,
    /// Delete only from these nodes (`None`: from all).
    pub from_nodes: Option<Vec<String>>,
    /// How long the server waits for the nodes to confirm.
    #[serde(with = "crate::serde::time_span::option")]
    pub time_to_wait_for_confirmation: Option<Duration>,
}

impl DeleteDatabasesParameters {
    /// Parameters deleting the given databases.
    pub fn new<I, S>(database_names: I, hard_delete: bool) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            database_names: database_names.into_iter().map(Into::into).collect(),
            hard_delete,
            from_nodes: None,
            time_to_wait_for_confirmation: None,
        }
    }

    /// Sets [`from_nodes`](Self::from_nodes).
    pub fn from_nodes<I, S>(mut self, nodes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.from_nodes = Some(nodes.into_iter().map(Into::into).collect());
        self
    }

    /// Sets [`time_to_wait_for_confirmation`](Self::time_to_wait_for_confirmation).
    pub fn time_to_wait_for_confirmation(mut self, timeout: Duration) -> Self {
        self.time_to_wait_for_confirmation = Some(timeout);
        self
    }
}

/// Deletes databases.
#[derive(Debug, Clone)]
pub struct DeleteDatabasesOperation {
    parameters: DeleteDatabasesParameters,
}

impl DeleteDatabasesOperation {
    /// Port of `DeleteDatabasesOperation(databaseName, hardDelete)`; add a node with
    /// [`from_node`](Self::from_node) and a timeout with
    /// [`time_to_wait_for_confirmation`](Self::time_to_wait_for_confirmation).
    pub fn new(database_name: impl Into<String>, hard_delete: bool) -> Self {
        Self {
            parameters: DeleteDatabasesParameters::new([database_name.into()], hard_delete),
        }
    }

    /// Port of `DeleteDatabasesOperation(databaseName, shardNumber, hardDelete, fromNode,
    /// timeToWaitForConfirmation)`: deletes one shard of a sharded database from a node.
    pub fn for_shard(
        database_name: &str,
        shard_number: i32,
        hard_delete: bool,
        from_node: impl Into<String>,
    ) -> Result<Self> {
        Ok(
            Self::new(to_shard_name(database_name, shard_number)?, hard_delete)
                .from_node(from_node),
        )
    }

    /// Port of the `fromNode` argument: delete the database only from this node.
    #[must_use]
    pub fn from_node(mut self, node_tag: impl Into<String>) -> Self {
        self.parameters.from_nodes = Some(vec![node_tag.into()]);
        self
    }

    /// Port of the `timeToWaitForConfirmation` argument.
    #[must_use]
    pub fn time_to_wait_for_confirmation(mut self, timeout: Duration) -> Self {
        self.parameters.time_to_wait_for_confirmation = Some(timeout);
        self
    }

    /// Port of `DeleteDatabasesOperation(Parameters)`: validates the names. Shards
    /// (`name$1`) need [`from_nodes`](DeleteDatabasesParameters::from_nodes).
    pub fn with_parameters(parameters: DeleteDatabasesParameters) -> Result<Self> {
        if parameters.database_names.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'DatabaseNames')",
            ));
        }
        for name in &parameters.database_names {
            let mut database_name = name.as_str();
            if let Some((name, _)) = shard_number_and_database_name(name)? {
                database_name = name;
                if parameters.from_nodes.is_none() {
                    return Err(Error::invalid_argument(
                        "Must specify node when deleting a shard.",
                    ));
                }
            }
            ResourceNameValidator::assert_valid_database_name(database_name)?;
        }
        Ok(Self { parameters })
    }

    /// The parameters sent to the server.
    pub fn parameters(&self) -> &DeleteDatabasesParameters {
        &self.parameters
    }
}

/// Port of `ClientShardHelper.ToShardName`.
fn to_shard_name(database_name: &str, shard_number: i32) -> Result<String> {
    if database_name.contains('$') {
        return Err(Error::invalid_argument(format!(
            "Expected a non shard name but got {database_name}"
        )));
    }
    ResourceNameValidator::assert_valid_database_name(database_name)?;
    if shard_number < 0 {
        return Err(Error::invalid_argument("Shard number must be non-negative"));
    }
    Ok(format!("{database_name}${shard_number}"))
}

/// Port of `ClientShardHelper.TryGetShardNumberAndDatabaseName`.
fn shard_number_and_database_name(name: &str) -> Result<Option<(&str, i32)>> {
    let Some((database_name, shard)) = name.split_once('$') else {
        return Ok(None);
    };
    let shard_number = shard.parse().map_err(|_| {
        Error::invalid_argument(format!(
            "Unable to parse sharded database name: {database_name}"
        ))
    })?;
    Ok(Some((database_name, shard_number)))
}

impl ServerOperation for DeleteDatabasesOperation {
    type Command = DeleteDatabaseCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<DeleteDatabaseCommand> {
        DeleteDatabaseCommand::new(&self.parameters)
    }
}

/// `DELETE /admin/databases` (C#'s private `DeleteDatabasesOperation.DeleteDatabaseCommand`).
#[derive(Debug, Clone)]
pub struct DeleteDatabaseCommand {
    parameters: RequestBody,
    raft_unique_request_id: String,
    result: Option<DeleteDatabaseResult>,
}

impl DeleteDatabaseCommand {
    /// A command deleting the databases in `parameters`.
    pub fn new(parameters: &DeleteDatabasesParameters) -> Result<Self> {
        Ok(Self {
            parameters: RequestBody::json(parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for DeleteDatabaseCommand {
    type Result = DeleteDatabaseResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(
            RavenRequest::delete(format!("{}/admin/databases", node.url))
                .with_body(self.parameters.clone()),
        )
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the delete database result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> DeleteDatabaseResult {
        take_result(self.result, "DeleteDatabaseCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let command = DeleteDatabasesOperation::new("Northwind", true)
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://a:8080", ""))
            .unwrap();
        assert_eq!(request.method, http::Method::DELETE);
        assert_eq!(request.url, "http://a:8080/admin/databases");
        assert_eq!(
            &request.body.unwrap().as_bytes()[..],
            br#"{"DatabaseNames":["Northwind"],"HardDelete":true,"FromNodes":null,"TimeToWaitForConfirmation":null}"#
        );
        let parameters = DeleteDatabasesParameters::new(["a", "b"], false)
            .from_nodes(["A"])
            .time_to_wait_for_confirmation(Duration::from_secs(30));
        assert_eq!(
            serde_json::to_string(&parameters).unwrap(),
            r#"{"DatabaseNames":["a","b"],"HardDelete":false,"FromNodes":["A"],"TimeToWaitForConfirmation":"00:00:30"}"#
        );
        assert!(
            DeleteDatabasesOperation::with_parameters(DeleteDatabasesParameters::new(
                Vec::<String>::new(),
                true
            ))
            .is_err()
        );
    }

    #[test]
    fn validates_shards() {
        let operation = DeleteDatabasesOperation::for_shard("db", 1, true, "A").unwrap();
        assert_eq!(operation.parameters().database_names, ["db$1"]);
        assert_eq!(
            operation.parameters().from_nodes,
            Some(vec!["A".to_owned()])
        );
        assert!(DeleteDatabasesOperation::for_shard("db$1", 1, true, "A").is_err());
        assert!(DeleteDatabasesOperation::for_shard("db", -1, true, "A").is_err());
        assert!(matches!(
            DeleteDatabasesOperation::with_parameters(DeleteDatabasesParameters::new(["db$1"], true)),
            Err(Error::InvalidArgument { message, .. }) if message == "Must specify node when deleting a shard."
        ));
        assert!(
            DeleteDatabasesOperation::with_parameters(
                DeleteDatabasesParameters::new(["db$x"], true).from_nodes(["A"])
            )
            .is_err()
        );
        assert!(
            DeleteDatabasesOperation::with_parameters(
                DeleteDatabasesParameters::new(["db$0"], true).from_nodes(["A"])
            )
            .is_ok()
        );
    }

    #[test]
    fn reads_the_result() {
        let mut command =
            DeleteDatabaseCommand::new(&DeleteDatabasesParameters::new(["db"], true)).unwrap();
        command
            .set_response(
                Some(br#"{"RaftCommandIndex":9,"PendingDeletes":[]}"#),
                false,
            )
            .unwrap();
        assert_eq!(command.into_result().raft_command_index, 9);
    }
}
