//! Port of `Raven.Client.Documents.Operations.Analyzers`: `PutAnalyzersOperation.cs` and
//! `DeleteAnalyzerOperation.cs` (analyzers of one database; the server-wide ones are in
//! [`server_wide::operations::analyzers`](crate::server_wide::operations::analyzers)).
//!
//! The definitions are [`AnalyzerDefinition`]s.

use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::analysis::AnalyzerDefinition;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::Serialize;

/// Adds or replaces analyzers of the database (C#'s `PutAnalyzersOperation`).
#[derive(Debug, Clone)]
pub struct PutAnalyzersOperation {
    definitions: Vec<AnalyzerDefinition>,
}

impl PutAnalyzersOperation {
    /// Port of `PutAnalyzersOperation(params AnalyzerDefinition[])`. Fails if there
    /// are no definitions or one has no name.
    pub fn new(definitions: impl IntoIterator<Item = AnalyzerDefinition>) -> Result<Self> {
        let definitions: Vec<AnalyzerDefinition> = definitions.into_iter().collect();
        if definitions.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'analyzersToAdd')",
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

impl MaintenanceOperation for PutAnalyzersOperation {
    type Command = PutAnalyzersCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<PutAnalyzersCommand> {
        Ok(PutAnalyzersCommand {
            // C# writes the definitions with a JSON writer: {"Analyzers":[…]}.
            body: RequestBody::json(&AnalyzersBody {
                analyzers: &self.definitions,
            })?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct AnalyzersBody<'a> {
    analyzers: &'a [AnalyzerDefinition],
}

/// `PUT /databases/{db}/admin/analyzers` with `{"Analyzers":[…]}` (C#'s private `PutAnalyzersCommand`).
#[derive(Debug, Clone)]
pub struct PutAnalyzersCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for PutAnalyzersCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!(
            "{}/databases/{}/admin/analyzers",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Deletes a analyzer of the database (C#'s `DeleteAnalyzerOperation`).
#[derive(Debug, Clone)]
pub struct DeleteAnalyzerOperation {
    name: String,
}

impl DeleteAnalyzerOperation {
    /// Port of `DeleteAnalyzerOperation(analyzerName)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl MaintenanceOperation for DeleteAnalyzerOperation {
    type Command = DeleteAnalyzerCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<DeleteAnalyzerCommand> {
        Ok(DeleteAnalyzerCommand {
            name: self.name.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `DELETE /databases/{db}/admin/analyzers?name=…` (C#'s private `DeleteAnalyzerCommand`).
#[derive(Debug, Clone)]
pub struct DeleteAnalyzerCommand {
    name: String,
    raft_unique_request_id: String,
}

impl RavenCommand for DeleteAnalyzerCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/admin/analyzers?name={}",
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
        assert!(PutAnalyzersOperation::new(Vec::new()).is_err());
        assert!(PutAnalyzersOperation::new([AnalyzerDefinition::default()]).is_err());
        let operation = PutAnalyzersOperation::new([AnalyzerDefinition::new("a", "x")]).unwrap();
        let command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let RequestBody::Json(body) = command.body else {
            panic!("a JSON body")
        };
        assert_eq!(&body[..], br#"{"Analyzers":[{"Name":"a","Code":"x"}]}"#);
    }

    #[test]
    fn builds_database_urls() {
        let node = ServerNode::new("http://a:8080", "db");
        let put = PutAnalyzersOperation::new([AnalyzerDefinition::new("a b", "x")])
            .unwrap()
            .get_command(&DocumentConventions::default())
            .unwrap()
            .create_request(&node)
            .unwrap();
        assert_eq!(put.method, http::Method::PUT);
        assert_eq!(put.url, "http://a:8080/databases/db/admin/analyzers");
        let delete = DeleteAnalyzerOperation::new("a b")
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert!(delete.raft_unique_request_id().is_some());
        let delete = delete.create_request(&node).unwrap();
        assert_eq!(delete.method, http::Method::DELETE);
        assert_eq!(
            delete.url,
            "http://a:8080/databases/db/admin/analyzers?name=a%20b"
        );
    }
}
