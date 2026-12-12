//! Port of `Raven.Client.ServerWide.Operations.Analyzers`: `PutServerWideAnalyzersOperation.cs` and
//! `DeleteServerWideAnalyzerOperation.cs` (analyzers available to every database).
//!
//! The definitions are `AnalyzerDefinition`s, ported with the indexes; until then any
//! serializable value with PascalCase fields (`Name`, `Code`) is accepted.

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::util::{RaftIdGenerator, escape_data_string};
use bytes::Bytes;
use serde::Serialize;
use serde_json::Value;

/// Adds or replaces server-wide analyzers (C#'s `PutServerWideAnalyzersOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideAnalyzersOperation {
    /// Each definition as JSON, in its own field order.
    definitions: Vec<String>,
}

impl PutServerWideAnalyzersOperation {
    /// Port of `PutServerWideAnalyzersOperation(params AnalyzerDefinition[])`: each definition
    /// serializes to an object with a `Name`. Fails if there are none or one has no name.
    pub fn new<I, D>(definitions: I) -> Result<Self>
    where
        I: IntoIterator<Item = D>,
        D: Serialize,
    {
        let definitions = definitions
            .into_iter()
            .map(|d| {
                serde_json::to_string(&d)
                    .map_err(|e| Error::serialization("the analyzer definition", e))
            })
            .collect::<Result<Vec<_>>>()?;
        if definitions.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'analyzersToAdd')",
            ));
        }
        for definition in &definitions {
            let value: Value = serde_json::from_str(definition)
                .map_err(|e| Error::deserialization("the analyzer definition", e))?;
            if !value.get("Name").is_some_and(Value::is_string) {
                return Err(Error::invalid_argument(
                    "Value cannot be null. (Parameter 'Name')",
                ));
            }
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
            body: RequestBody::Json(Bytes::from(format!(
                "{{\"Analyzers\":[{}]}}",
                self.definitions.join(",")
            ))),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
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
        assert!(PutServerWideAnalyzersOperation::new(Vec::<Value>::new()).is_err());
        assert!(PutServerWideAnalyzersOperation::new([serde_json::json!({"Code": "x"})]).is_err());
        assert!(
            PutServerWideAnalyzersOperation::new([serde_json::json!({"Name": "a", "Code": "x"})])
                .is_ok()
        );
    }
}
