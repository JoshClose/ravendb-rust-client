//! Port of `Raven.Client/Documents/Operations/Indexes/SetIndexesLockOperation.cs`.

use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::IndexLockMode;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use crate::util::RaftIdGenerator;
use serde::Serialize;

/// Sets the lock mode of static indexes (C#'s `SetIndexesLockOperation`). Auto indexes
/// can't be locked: naming one fails.
#[derive(Debug, Clone)]
pub struct SetIndexesLockOperation {
    parameters: Parameters,
}

/// Port of `SetIndexesLockOperation.Parameters`, the request body.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "PascalCase")]
struct Parameters {
    index_names: Vec<String>,
    mode: IndexLockMode,
}

impl SetIndexesLockOperation {
    /// Port of `SetIndexesLockOperation(indexName, mode)`.
    pub fn new(index_name: impl Into<String>, mode: IndexLockMode) -> Self {
        Self::for_indexes([index_name.into()], mode)
    }

    /// Port of `SetIndexesLockOperation(parameters)`: the same mode for several indexes.
    pub fn for_indexes<I, S>(index_names: I, mode: IndexLockMode) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            parameters: Parameters {
                index_names: index_names.into_iter().map(Into::into).collect(),
                mode,
            },
        }
    }
}

impl MaintenanceOperation for SetIndexesLockOperation {
    type Command = SetIndexesLockCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        if self.parameters.index_names.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'IndexNames')",
            ));
        }
        // Check for auto-indexes - we do not set lock for auto-indexes
        if self.parameters.index_names.iter().any(|name| {
            name.get(..5)
                .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Auto/"))
        }) {
            return Err(Error::invalid_operation(
                "'Indexes list contains Auto-Indexes. Lock Mode' is not set for Auto-Indexes.",
            ));
        }
        Ok(SetIndexesLockCommand {
            body: RequestBody::json(&self.parameters)?,
            raft_unique_request_id: RaftIdGenerator::new_id(),
        })
    }
}

/// `POST /databases/{database}/indexes/set-lock` (C#'s
/// `SetIndexesLockOperation.SetIndexLockCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct SetIndexesLockCommand {
    body: RequestBody,
    raft_unique_request_id: String,
}

impl RavenCommand for SetIndexesLockCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/indexes/set-lock",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
