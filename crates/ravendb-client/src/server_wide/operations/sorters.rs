//! Port of `Raven.Client.ServerWide.Operations.Sorters`: `PutServerWideSortersOperation.cs` and
//! `DeleteServerWideSorterOperation.cs` (sorters available to every database).
//!
//! The definitions are [`SorterDefinition`]s.

use crate::documents::conventions::DocumentConventions;
use crate::documents::queries::sorting::SorterDefinition;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::server_wide::operations::ServerOperation;
use crate::util::{RaftIdGenerator, escape_data_string};
use serde::Serialize;

/// Adds or replaces server-wide sorters (C#'s `PutServerWideSortersOperation`).
#[derive(Debug, Clone)]
pub struct PutServerWideSortersOperation {
    definitions: Vec<SorterDefinition>,
}

impl PutServerWideSortersOperation {
    /// Port of `PutServerWideSortersOperation(params SorterDefinition[])`. Fails if there are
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

impl ServerOperation for PutServerWideSortersOperation {
    type Command = PutServerWideSortersCommand;

    fn get_command(
        &self,
        _conventions: &DocumentConventions,
    ) -> Result<PutServerWideSortersCommand> {
        Ok(PutServerWideSortersCommand {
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
        assert!(PutServerWideSortersOperation::new(Vec::new()).is_err());
        assert!(PutServerWideSortersOperation::new([SorterDefinition::default()]).is_err());
        let operation =
            PutServerWideSortersOperation::new([SorterDefinition::new("a", "x")]).unwrap();
        let command = operation
            .get_command(&DocumentConventions::default())
            .unwrap();
        let RequestBody::Json(body) = command.body else {
            panic!("a JSON body")
        };
        assert_eq!(&body[..], br#"{"Sorters":[{"Name":"a","Code":"x"}]}"#);
    }
}
