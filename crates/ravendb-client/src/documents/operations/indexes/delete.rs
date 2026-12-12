//! Port of `Raven.Client/Documents/Operations/Indexes/DeleteIndexOperation.cs`.

use super::void_command;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::util::escape_data_string;

/// Deletes an index (C#'s `DeleteIndexOperation`). Deleting an index that doesn't exist
/// succeeds.
#[derive(Debug, Clone)]
pub struct DeleteIndexOperation {
    index_name: String,
}

impl DeleteIndexOperation {
    /// An operation deleting the index named `index_name`.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
        }
    }
}

impl MaintenanceOperation for DeleteIndexOperation {
    type Command = DeleteIndexCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(DeleteIndexCommand::new(format!(
            "/indexes?name={}",
            escape_data_string(&self.index_name)
        )))
    }
}

void_command! {
    /// `DELETE /databases/{database}/indexes?name=…` (C#'s
    /// `DeleteIndexOperation.DeleteIndexCommand`, a Raft command).
    DeleteIndexCommand, http::Method::DELETE, raft = true
}
