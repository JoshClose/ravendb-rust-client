//! Port of `Raven.Client/Documents/Operations/Indexes/PutIndexesOperation.cs`.

use super::{Results, read};
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::{IndexDefinition, PutIndexResult};
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::RaftIdGenerator;
use serde::Serialize;

/// Creates or updates indexes (C#'s `PutIndexesOperation`).
///
/// Every definition needs a name and at least one map. An index whose definition didn't
/// change is left as it is; a changed one is rebuilt (side by side unless its deployment mode
/// says otherwise).
#[derive(Debug, Clone)]
pub struct PutIndexesOperation {
    indexes: Vec<IndexDefinition>,
}

impl PutIndexesOperation {
    /// An operation putting `indexes`. Sending it fails if there are none.
    pub fn new(indexes: impl IntoIterator<Item = IndexDefinition>) -> Self {
        Self {
            indexes: indexes.into_iter().collect(),
        }
    }
}

impl MaintenanceOperation for PutIndexesOperation {
    type Command = PutIndexesCommand;

    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command> {
        PutIndexesCommand::new(conventions, &self.indexes)
    }
}

/// `PUT /databases/{database}/admin/indexes`, or `/indexes` when every index is a JavaScript
/// index (C#'s private `PutIndexesOperation.PutIndexesCommand`, a Raft command).
#[derive(Debug, Clone)]
pub struct PutIndexesCommand {
    body: RequestBody,
    all_javascript_indexes: bool,
    raft_unique_request_id: String,
    result: Option<Vec<PutIndexResult>>,
}

#[derive(Serialize)]
struct Body<'a> {
    #[serde(rename = "Indexes")]
    indexes: &'a [IndexDefinition],
}

impl PutIndexesCommand {
    /// A command putting `indexes`.
    pub fn new(_conventions: &DocumentConventions, indexes: &[IndexDefinition]) -> Result<Self> {
        if indexes.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'indexToAdd')",
            ));
        }
        let mut all_javascript_indexes = true;
        for index in indexes {
            // We validate on the server that it is indeed a javascript index.
            if !index.index_type()?.is_javascript() {
                all_javascript_indexes = false;
            }
            if index.name.is_empty() {
                return Err(Error::invalid_argument(
                    "Value cannot be null. (Parameter 'Name')",
                ));
            }
            index.source_type()?;
        }
        Ok(Self {
            body: RequestBody::json(&Body { indexes })?,
            all_javascript_indexes,
            raft_unique_request_id: RaftIdGenerator::new_id(),
            result: None,
        })
    }
}

impl RavenCommand for PutIndexesCommand {
    type Result = Vec<PutIndexResult>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let path = if self.all_javascript_indexes {
            "/indexes"
        } else {
            "/admin/indexes"
        };
        Ok(
            RavenRequest::put(format!("{}/databases/{}{path}", node.url, node.database))
                .with_body(self.body.clone()),
        )
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results: Results<PutIndexResult> = read(response, "the put indexes result")?;
        self.result = Some(results.results);
        Ok(())
    }

    fn into_result(self) -> Vec<PutIndexResult> {
        take_result(self.result, "PutIndexesCommand")
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        Some(&self.raft_unique_request_id)
    }
}
