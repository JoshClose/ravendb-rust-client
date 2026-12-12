//! Port of `Raven.Client.ServerWide.Operations.Analyzers`: `PutServerWideAnalyzersOperation.cs` and
//! `DeleteServerWideAnalyzerOperation.cs` (analyzers available to every database).
//!
//! The definitions are [`AnalyzerDefinition`]s.

use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::analysis::AnalyzerDefinition;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::Serialize;

/// Adds or replaces server-wide analyzers (C#'s `PutServerWideAnalyzersOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideAnalyzersOperation {
    definitions: Vec<AnalyzerDefinition>,
}

impl PutServerWideAnalyzersOperation {
    /// Port of `PutServerWideAnalyzersOperation(params AnalyzerDefinition[])`. Fails if there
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

impl ServerOperation for PutServerWideAnalyzersOperation {
    type Command = PutServerWideAnalyzersCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutServerWideAnalyzersCommand> {
        Ok(PutServerWideAnalyzersCommand {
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

/// `PUT /admin/analyzers` with `{"Analyzers":[…]}` (C#'s private `PutServerWideAnalyzersCommand`).
#[derive(Debug, Clone)]
pub struct PutServerWideAnalyzersCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for PutServerWideAnalyzersCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!("{}/admin/analyzers", node.url)).with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Deletes a server-wide analyzer (C#'s `DeleteServerWideAnalyzerOperation`).
#[derive(Debug, Clone)]
pub struct DeleteServerWideAnalyzerOperation {
    name: String,
}

impl DeleteServerWideAnalyzerOperation {
    /// Port of `DeleteServerWideAnalyzerOperation(analyzerName)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl ServerOperation for DeleteServerWideAnalyzerOperation {
    type Command = DeleteServerWideAnalyzerCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<DeleteServerWideAnalyzerCommand> {
        Ok(DeleteServerWideAnalyzerCommand {
            name: self.name.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `DELETE /admin/analyzers?name=…` (C#'s private `DeleteServerWideAnalyzerCommand`).
#[derive(Debug, Clone)]
pub struct DeleteServerWideAnalyzerCommand {
    name: String,
    raft_unique_request_id: String,
}

impl RavenCommand for DeleteServerWideAnalyzerCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/admin/analyzers?name={}",
            node.url,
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
        assert!(PutServerWideAnalyzersOperation::new(Vec::new()).is_err());
        assert!(PutServerWideAnalyzersOperation::new([AnalyzerDefinition::default()]).is_err());
        let operation =
            PutServerWideAnalyzersOperation::new([AnalyzerDefinition::new("a", "x")]).unwrap();
        let command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let RequestBody::Json(body) = command.body else {
            panic!("a JSON body")
        };
        assert_eq!(&body[..], br#"{"Analyzers":[{"Name":"a","Code":"x"}]}"#);
    }
}
