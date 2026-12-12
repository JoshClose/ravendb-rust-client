//! Port of `Raven.Client/ServerWide/Operations/CreateDatabaseOperation.cs` and
//! `DatabasePutResult.cs`.

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::server_wide::{DatabaseRecord, DatabaseTopology};
use crate::util::{RaftIdGenerator, ResourceNameValidator};
use serde::Deserialize;

/// Port of `DatabasePutResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabasePutResult {
    /// The Raft index of the command that created the database.
    #[serde(default)]
    pub raft_command_index: i64,
    /// The database name.
    #[serde(default)]
    pub name: Option<String>,
    /// The database group.
    #[serde(default)]
    pub topology: Option<DatabaseTopology>,
    /// The nodes the database was added to.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub nodes_added_to: Vec<String>,
    /// Whether the database is sharded.
    #[serde(default)]
    pub shards_defined: bool,
}

/// Creates a database.
#[derive(Debug, Clone)]
pub struct CreateDatabaseOperation {
    database_record: DatabaseRecord,
    replication_factor: i32,
}

impl CreateDatabaseOperation {
    /// Port of `CreateDatabaseOperation(DatabaseRecord)` and
    /// `CreateDatabaseOperation(Action<IDatabaseRecordBuilderInitializer>)`: takes a
    /// [`DatabaseRecord`] or a [`DatabaseRecordBuilder`](super::DatabaseRecordBuilder). The
    /// replication factor is the topology's, or 1.
    pub fn new(database_record: impl Into<DatabaseRecord>) -> Result<Self> {
        let database_record = database_record.into();
        ResourceNameValidator::assert_valid_database_name(&database_record.database_name)?;
        let replication_factor = database_record
            .topology
            .as_ref()
            .map(|t| t.replication_factor)
            .filter(|&f| f > 0)
            .unwrap_or(1);
        Ok(Self {
            database_record,
            replication_factor,
        })
    }

    /// Port of `CreateDatabaseOperation(DatabaseRecord, int replicationFactor)`.
    pub fn with_replication_factor(
        database_record: impl Into<DatabaseRecord>,
        replication_factor: i32,
    ) -> Result<Self> {
        let database_record = database_record.into();
        if replication_factor <= 0 {
            return Err(Error::invalid_argument("replicationFactor"));
        }
        ResourceNameValidator::assert_valid_database_name(&database_record.database_name)?;
        Ok(Self {
            database_record,
            replication_factor,
        })
    }
}

impl ServerOperation for CreateDatabaseOperation {
    type Command = CreateDatabaseCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<CreateDatabaseCommand> {
        CreateDatabaseCommand::new(self.database_record.clone(), self.replication_factor, None)
    }
}

/// `PUT /admin/databases?name=…&replicationFactor=…` (C#'s internal
/// `CreateDatabaseOperation.CreateDatabaseCommand`).
#[derive(Debug, Clone)]
pub struct CreateDatabaseCommand {
    database_record: DatabaseRecord,
    replication_factor: i32,
    etag: Option<i64>,
    raft_unique_request_id: String,
    result: Option<DatabasePutResult>,
}

impl CreateDatabaseCommand {
    /// A command creating the database; with `etag`, the server checks the record's etag.
    pub fn new(
        database_record: DatabaseRecord,
        replication_factor: i32,
        etag: Option<i64>,
    ) -> Result<Self> {
        ResourceNameValidator::assert_valid_database_name(&database_record.database_name)?;
        Ok(Self {
            database_record,
            replication_factor,
            etag,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for CreateDatabaseCommand {
    type Result = DatabasePutResult;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = format!(
            "{}/admin/databases?name={}&replicationFactor={}",
            node.url, self.database_record.database_name, self.replication_factor
        );
        let mut request =
            RavenRequest::put(url).with_body(RequestBody::json(&self.database_record)?);
        if let Some(etag) = self.etag {
            request.add_header(crate::constants::headers::ETAG, &format!("\"{etag}\""))?;
        }
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the database put result", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> DatabasePutResult {
        take_result(self.result, "CreateDatabaseCommand")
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
        let operation = CreateDatabaseOperation::new(DatabaseRecord::new("Northwind")).unwrap();
        let command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://a:8080", ""))
            .unwrap();
        assert_eq!(request.method, http::Method::PUT);
        assert_eq!(
            request.url,
            "http://a:8080/admin/databases?name=Northwind&replicationFactor=1"
        );
        assert!(
            command
                .raft_unique_request_id()
                .is_some_and(|id| id.len() == 36)
        );
        assert!(!request.headers.contains_key("ETag"));
    }

    #[test]
    fn validates_the_name_and_replication_factor() {
        assert!(CreateDatabaseOperation::new(DatabaseRecord::new("bad/name")).is_err());
        assert!(
            CreateDatabaseOperation::with_replication_factor(DatabaseRecord::new("db"), 0).is_err()
        );
    }

    #[test]
    fn reads_the_result() {
        let mut command =
            CreateDatabaseCommand::new(DatabaseRecord::new("db"), 1, Some(5)).unwrap();
        let request = command
            .create_request(&ServerNode::new("http://a", ""))
            .unwrap();
        assert_eq!(request.headers["ETag"], "\"5\"");
        command
            .set_response(
                Some(br#"{"RaftCommandIndex":12,"Name":"db","Topology":{"Members":["A"],"ReplicationFactor":1},"NodesAddedTo":["http://a"],"ShardsDefined":false}"#),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.raft_command_index, 12);
        assert_eq!(result.topology.unwrap().members, ["A"]);
    }
}
