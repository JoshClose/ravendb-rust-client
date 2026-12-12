//! Port of `Raven.Client/ServerWide/Operations/GetDatabaseRecordOperation.cs`.

use super::ServerOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::server_wide::DatabaseRecordWithEtag;

/// Reads a database's record; `None` when the database doesn't exist.
#[derive(Debug, Clone)]
pub struct GetDatabaseRecordOperation {
    database: String,
}

impl GetDatabaseRecordOperation {
    /// Port of `GetDatabaseRecordOperation(database)`.
    pub fn new(database: impl Into<String>) -> Self {
        Self {
            database: database.into(),
        }
    }
}

impl ServerOperation for GetDatabaseRecordOperation {
    type Command = GetDatabaseRecordCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<GetDatabaseRecordCommand> {
        Ok(GetDatabaseRecordCommand {
            database: self.database.clone(),
            result: None,
        })
    }
}

/// `GET /admin/databases?name=…` (C#'s private
/// `GetDatabaseRecordOperation.GetDatabaseRecordCommand`).
#[derive(Debug, Clone)]
pub struct GetDatabaseRecordCommand {
    database: String,
    result: Option<DatabaseRecordWithEtag>,
}

impl RavenCommand for GetDatabaseRecordCommand {
    type Result = Option<DatabaseRecordWithEtag>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // C# doesn't encode the name; database names can't hold characters that need it.
        Ok(RavenRequest::get(format!(
            "{}/admin/databases?name={}",
            node.url, self.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            None => None,
            Some(response) => Some(
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the database record", e))?,
            ),
        };
        Ok(())
    }

    fn into_result(self) -> Option<DatabaseRecordWithEtag> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_and_reads_the_record() {
        let mut command = GetDatabaseRecordOperation::new("db")
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", ""))
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(request.url, "http://127.0.0.1:8080/admin/databases?name=db");
        assert!(!command.is_read_request());
        command
            .set_response(
                Some(include_bytes!(
                    "../../../tests/fixtures/commands/responses/database_record.json"
                )),
                false,
            )
            .unwrap();
        let record = command.clone().into_result().unwrap();
        assert_eq!(record.etag, 3);
        assert_eq!(record.database_name, "fixtures");
        command.set_response(None, false).unwrap();
        assert!(command.into_result().is_none());
    }
}
