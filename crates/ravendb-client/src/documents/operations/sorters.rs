//! Port of `Raven.Client.Documents.Operations.Sorters`: `PutSortersOperation.cs` and
//! `DeleteSorterOperation.cs` (sorters of one database; the server-wide ones are in
//! [`server_wide::operations::sorters`](crate::server_wide::operations::sorters)).
//!
//! The definitions are [`SorterDefinition`]s.

use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::documents::queries::sorting::SorterDefinition;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::Serialize;

/// Adds or replaces sorters of the database (C#'s `PutSortersOperation`).
#[derive(Debug, Clone)]
pub struct PutSortersOperation {
    definitions: Vec<SorterDefinition>,
}

impl PutSortersOperation {
    /// Port of `PutSortersOperation(params SorterDefinition[])`. Fails if there are
    /// no definitions or one has no name.
    pub fn new(definitions: impl IntoIterator<Item = SorterDefinition>) -> Result<Self> {
        let definitions: Vec<SorterDefinition> = definitions.into_iter().collect();
        if definitions.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'sortersToAdd')",
            ));
        }
        if definitions.iter().any(|d| d.name.is_none()) {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'Name')",
            ));
        }
        Ok(Self { definitions })
    }
}

impl MaintenanceOperation for PutSortersOperation {
    type Command = PutSortersCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<PutSortersCommand> {
        Ok(PutSortersCommand {
            // C# writes the definitions with a JSON writer: {"Sorters":[…]}.
            body: RequestBody::json(&SortersBody {
                sorters: &self.definitions,
            })?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct SortersBody<'a> {
    sorters: &'a [SorterDefinition],
}

/// `PUT /databases/{db}/admin/sorters` with `{"Sorters":[…]}` (C#'s private `PutSortersCommand`).
#[derive(Debug, Clone)]
pub struct PutSortersCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for PutSortersCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/sorters",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Deletes a sorter of the database (C#'s `DeleteSorterOperation`).
#[derive(Debug, Clone)]
pub struct DeleteSorterOperation {
    name: String,
}

impl DeleteSorterOperation {
    /// Port of `DeleteSorterOperation(sorterName)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl MaintenanceOperation for DeleteSorterOperation {
    type Command = DeleteSorterCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<DeleteSorterCommand> {
        Ok(DeleteSorterCommand {
            name: self.name.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `DELETE /databases/{db}/admin/sorters?name=…` (C#'s private `DeleteSorterCommand`).
#[derive(Debug, Clone)]
pub struct DeleteSorterCommand {
    name: String,
    raft_unique_request_id: String,
}

impl RavenCommand for DeleteSorterCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/sorters?name={}",
            node.url,
            node.database,
            escape_data_string(&self.name)
        )))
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
    fn needs_named_definitions() {
        assert!(PutSortersOperation::new(Vec::new()).is_err());
        assert!(PutSortersOperation::new([SorterDefinition::default()]).is_err());
        let operation = PutSortersOperation::new([SorterDefinition::new("a", "x")]).unwrap();
        let command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let RequestBody::Json(body) = command.body else {
            panic!("a JSON body")
        };
        assert_eq!(&body[..], br#"{"Sorters":[{"Name":"a","Code":"x"}]}"#);
    }

    #[test]
    fn builds_database_urls() {
        let node = ServerNode::new("http://a:8080", "db");
        let put = PutSortersOperation::new([SorterDefinition::new("a b", "x")])
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap()
            .create_request(&node)
            .unwrap();
        assert_eq!(put.method, http::Method::PUT);
        assert_eq!(put.url, "http://a:8080/databases/db/admin/sorters");
        let delete = DeleteSorterOperation::new("a b")
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert!(delete.raft_unique_request_id().is_some());
        let delete = delete.create_request(&node).unwrap();
        assert_eq!(delete.method, http::Method::DELETE);
        assert_eq!(
            delete.url,
            "http://a:8080/databases/db/admin/sorters?name=a%20b"
        );
    }
}
