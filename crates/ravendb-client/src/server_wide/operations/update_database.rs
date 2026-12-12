//! Port of `Raven.Client/ServerWide/Operations/UpdateDatabaseOperation.cs` and
//! `UpdateUnusedDatabasesOperation.cs`.

use super::{CreateDatabaseCommand, ServerOperation};
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::DatabaseRecord;
use crate::util::{RaftIdGenerator, ResourceNameValidator};
use serde::Serialize;

/// Replaces the record of an existing database (C#'s `UpdateDatabaseOperation`), if its etag
/// is still `etag` (from
/// [`GetDatabaseRecordOperation`](super::GetDatabaseRecordOperation)). Returns a
/// [`DatabasePutResult`](super::DatabasePutResult).
#[derive(Debug, Clone)]
pub struct UpdateDatabaseOperation {
    database_record: DatabaseRecord,
    replication_factor: i32,
    etag: i64,
}

impl UpdateDatabaseOperation {
    /// Port of `UpdateDatabaseOperation(databaseRecord, etag)`: the replication factor is the
    /// record topology's, which must be set.
    pub fn new(database_record: impl Into<DatabaseRecord>, etag: i64) -> Result<Self> {
        let database_record = database_record.into();
        ResourceNameValidator::assert_valid_database_name(&database_record.database_name)?;
        let Some(replication_factor) = database_record
            .topology
            .as_ref()
            .map(|t| t.replication_factor)
            .filter(|&f| f > 0)
        else {
            return Err(Error::invalid_argument(
                "databaseRecord.Topology.ReplicationFactor is missing.",
            ));
        };
        Ok(Self {
            database_record,
            replication_factor,
            etag,
        })
    }

    /// Port of `UpdateDatabaseOperation(databaseRecord, replicationFactor, etag)`.
    pub fn with_replication_factor(
        database_record: impl Into<DatabaseRecord>,
        replication_factor: i32,
        etag: i64,
    ) -> Result<Self> {
        let database_record = database_record.into();
        if replication_factor <= 0 {
            return Err(Error::invalid_argument("replicationFactor"));
        }
        ResourceNameValidator::assert_valid_database_name(&database_record.database_name)?;
        Ok(Self {
            database_record,
            replication_factor,
            etag,
        })
    }
}

impl ServerOperation for UpdateDatabaseOperation {
    type Command = CreateDatabaseCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<CreateDatabaseCommand> {
        CreateDatabaseCommand::new(
            self.database_record.clone(),
            self.replication_factor,
            Some(self.etag),
        )
    }
}

/// Port of `UpdateUnusedDatabasesOperation.Parameters` (internal in C#).
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "PascalCase")]
struct UnusedDatabasesParameters {
    database_ids: Vec<String>,
    validate: bool,
}

/// Sets the database ids that are no longer in use, so the server drops them from change
/// vectors (C#'s `UpdateUnusedDatabasesOperation`).
#[derive(Debug, Clone)]
pub struct UpdateUnusedDatabasesOperation {
    database_name: String,
    parameters: UnusedDatabasesParameters,
}

impl UpdateUnusedDatabasesOperation {
    /// Port of `UpdateUnusedDatabasesOperation(database, unusedDatabaseIds)`. The ids are a set
    /// (duplicates are dropped). Fails if the name is empty.
    pub fn new<I, S>(database_name: impl Into<String>, unused_database_ids: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let database_name = database_name.into();
        if database_name.is_empty() {
            return Err(Error::invalid_argument("database"));
        }
        let mut database_ids: Vec<String> = Vec::new();
        for id in unused_database_ids {
            let id = id.into();
            if !database_ids.contains(&id) {
                database_ids.push(id);
            }
        }
        Ok(Self {
            database_name,
            parameters: UnusedDatabasesParameters {
                database_ids,
                validate: false,
            },
        })
    }

    /// Port of the `validate` argument: have the server check that the ids aren't used.
    #[must_use]
    pub fn validate(mut self, validate: bool) -> Self {
        self.parameters.validate = validate;
        self
    }
}

impl ServerOperation for UpdateUnusedDatabasesOperation {
    type Command = UpdateUnusedDatabasesCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<UpdateUnusedDatabasesCommand> {
        Ok(UpdateUnusedDatabasesCommand {
            database_name: self.database_name.clone(),
            validate: self.parameters.validate,
            body: RequestBody::json(&self.parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /admin/databases/unused-ids?name=…` (C#'s private `UpdateUnusedDatabasesCommand`).
#[derive(Debug, Clone)]
pub struct UpdateUnusedDatabasesCommand {
    database_name: String,
    validate: bool,
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for UpdateUnusedDatabasesCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/admin/databases/unused-ids?name={}",
            node.url, self.database_name
        );
        if self.validate {
            url.push_str("&validate=true");
        }
        Ok(RavenRequest::post(url).with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_a_replication_factor() {
        let error = UpdateDatabaseOperation::new(DatabaseRecord::new("db"), 1).unwrap_err();
        assert!(error.to_string().contains("ReplicationFactor is missing"));
        assert!(
            UpdateDatabaseOperation::with_replication_factor(DatabaseRecord::new("db"), 0, 1)
                .is_err()
        );
        assert!(UpdateUnusedDatabasesOperation::new("", ["a"]).is_err());
        let operation = UpdateUnusedDatabasesOperation::new("db", ["a", "a", "b"]).unwrap();
        assert_eq!(operation.parameters.database_ids, ["a", "b"]);
    }
}
