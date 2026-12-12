//! Port of `Raven.Client/Documents/Operations/Indexes/SetIndexesPriorityOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::IndexPriority;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::RaftIdGenerator;
use serde::Serialize;

/// Sets the priority of indexes, static or auto (C#'s `SetIndexesPriorityOperation`).
#[derive(Debug, Clone)]
pub struct SetIndexesPriorityOperation {
    parameters: Parameters,
}

/// Port of `SetIndexesPriorityOperation.Parameters`, the request body.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Parameters {
    index_names: Vec<String>,
    priority: IndexPriority,
}

impl SetIndexesPriorityOperation {
    /// Port of `SetIndexesPriorityOperation(indexName, priority)`.
    pub fn new(index_name: impl Into<String>, priority: IndexPriority) -> Self {
        Self::for_indexes([index_name.into()], priority)
    }

    /// Port of `SetIndexesPriorityOperation(parameters)`: the same priority for several
    /// indexes.
    pub fn for_indexes<I, S>(index_names: I, priority: IndexPriority) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            parameters: Parameters {
                index_names: index_names.into_iter().map(Into::into).collect(),
                priority,
            },
        }
    }
}

impl MaintenanceOperation for SetIndexesPriorityOperation {
    type Command = SetIndexesPriorityCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        if self.parameters.index_names.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'IndexNames')",
            ));
        }
        Ok(SetIndexesPriorityCommand {
            body: RequestBody::json(&self.parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /databases/{database}/indexes/set-priority` (C#'s private
/// `SetIndexesPriorityOperation.SetIndexPriorityCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct SetIndexesPriorityCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for SetIndexesPriorityCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/indexes/set-priority",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
