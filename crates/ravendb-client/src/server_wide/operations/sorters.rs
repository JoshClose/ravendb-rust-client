//! Port of `Raven.Client.ServerWide.Operations.Sorters`: `PutServerWideSortersOperation.cs` and
//! `DeleteServerWideSorterOperation.cs` (sorters available to every database).
//!
//! The definitions are `SorterDefinition`s, ported with the indexes; until then any
//! serializable value with PascalCase fields (`Name`, `Code`) is accepted.

use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::util::{RaftIdGenerator, escape_data_string};
use bytes::Bytes;
use serde::Serialize;
use serde_json::Value;

/// Adds or replaces server-wide sorters (C#'s `PutServerWideSortersOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideSortersOperation {
    /// Each definition as JSON, in its own field order.
    definitions: Vec<String>,
}

impl PutServerWideSortersOperation {
    /// Port of `PutServerWideSortersOperation(params SorterDefinition[])`: each definition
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
                    .map_err(|e| Error::serialization("the sorter definition", e))
            })
            .collect::<Result<Vec<_>>>()?;
        if definitions.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'sortersToAdd')",
            ));
        }
        for definition in &definitions {
            let value: Value = serde_json::from_str(definition)
                .map_err(|e| Error::deserialization("the sorter definition", e))?;
            if !value.get("Name").is_some_and(Value::is_string) {
                return Err(Error::invalid_argument(
                    "Value cannot be null. (Parameter 'Name')",
                ));
            }
        }
        Ok(Self { definitions })
    }
}

impl ServerOperation for PutServerWideSortersOperation {
    type Command = PutServerWideSortersCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutServerWideSortersCommand> {
        Ok(PutServerWideSortersCommand {
            // C# writes the definitions with a JSON writer: {"Sorters":[…]}.
            body: RequestBody::Json(Bytes::from(format!(
                "{{\"Sorters\":[{}]}}",
                self.definitions.join(",")
            ))),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `PUT /admin/sorters` with `{"Sorters":[…]}` (C#'s private `PutServerWideSortersCommand`).
#[derive(Debug, Clone)]
pub struct PutServerWideSortersCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for PutServerWideSortersCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::put(format!("{}/admin/sorters", node.url)).with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}

/// Deletes a server-wide sorter (C#'s `DeleteServerWideSorterOperation`).
#[derive(Debug, Clone)]
pub struct DeleteServerWideSorterOperation {
    name: String,
}

impl DeleteServerWideSorterOperation {
    /// Port of `DeleteServerWideSorterOperation(sorterName)`.
    pub fn new(name: impl Into<String>) -> Self {
        Self { name: name.into() }
    }
}

impl ServerOperation for DeleteServerWideSorterOperation {
    type Command = DeleteServerWideSorterCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<DeleteServerWideSorterCommand> {
        Ok(DeleteServerWideSorterCommand {
            name: self.name.clone(),
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `DELETE /admin/sorters?name=…` (C#'s private `DeleteServerWideSorterCommand`).
#[derive(Debug, Clone)]
pub struct DeleteServerWideSorterCommand {
    name: String,
    raft_unique_request_id: String,
}

impl RavenCommand for DeleteServerWideSorterCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/admin/sorters?name={}",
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
        assert!(PutServerWideSortersOperation::new(Vec::<Value>::new()).is_err());
        assert!(PutServerWideSortersOperation::new([serde_json::json!({"Code": "x"})]).is_err());
        assert!(
            PutServerWideSortersOperation::new([serde_json::json!({"Name": "a", "Code": "x"})])
                .is_ok()
        );
    }
}
