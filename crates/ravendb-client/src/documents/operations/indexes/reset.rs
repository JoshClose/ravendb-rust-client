//! Port of `Raven.Client/Documents/Operations/Indexes/ResetIndexOperation.cs`.

use super::void_command;
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::IndexResetMode;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::util::escape_data_string;

/// Rebuilds an index from scratch (C#'s `ResetIndexOperation`), in place or side by side
/// (the server's default when no mode is given depends on its configuration).
#[derive(Debug, Clone)]
pub struct ResetIndexOperation {
    index_name: String,
    mode: Option<IndexResetMode>,
}

impl ResetIndexOperation {
    /// An operation resetting the index named `index_name`.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
            mode: None,
        }
    }

    /// Port of `ResetIndexOperation(indexName, indexResetMode)`: resets with `mode`.
    pub fn with_mode(index_name: impl Into<String>, mode: IndexResetMode) -> Self {
        Self {
            index_name: index_name.into(),
            mode: Some(mode),
        }
    }
}

impl MaintenanceOperation for ResetIndexOperation {
    type Command = ResetIndexCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        let mut path = format!("/indexes?name={}", escape_data_string(&self.index_name));
        if let Some(mode) = &self.mode {
            path.push_str("&mode=");
            path.push_str(mode.as_str());
        }
        Ok(ResetIndexCommand::new(path))
    }
}

void_command! {
    /// `RESET /databases/{database}/indexes?name=…[&mode=…]` (C#'s
    /// `ResetIndexOperation.ResetIndexCommand`).
    ResetIndexCommand, reset_method(), raft = false
}

/// RavenDB's custom `RESET` HTTP method.
fn reset_method() -> http::Method {
    http::Method::from_bytes(b"RESET").expect("RESET is a valid method token")
}
