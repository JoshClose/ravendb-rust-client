//! Ports of `Raven.Client/Documents/Operations/Indexes/EnableIndexOperation.cs` and
//! `DisableIndexOperation.cs`.

use super::void_command;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::Result;
use crate::util::escape_data_string;

/// Enables a disabled index (C#'s `EnableIndexOperation`), on the node that gets the
/// request or, with [`cluster_wide`](Self::cluster_wide), on every node.
#[derive(Debug, Clone)]
pub struct EnableIndexOperation {
    index_name: String,
    cluster_wide: bool,
}

impl EnableIndexOperation {
    /// An operation enabling the index named `index_name` on one node.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
            cluster_wide: false,
        }
    }

    /// Port of `EnableIndexOperation(indexName, clusterWide)`.
    pub fn cluster_wide(mut self, cluster_wide: bool) -> Self {
        self.cluster_wide = cluster_wide;
        self
    }
}

impl MaintenanceOperation for EnableIndexOperation {
    type Command = EnableIndexCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(EnableIndexCommand::new(state_path(
            "enable",
            &self.index_name,
            self.cluster_wide,
        )))
    }
}

void_command! {
    /// `POST /databases/{database}/admin/indexes/enable?name=…&clusterWide=…` (C#'s
    /// `EnableIndexOperation.EnableIndexCommand`, a Raft command).
    EnableIndexCommand, http::Method::POST, raft = true
}

/// Disables an index (C#'s `DisableIndexOperation`): it stops indexing and can't be queried,
/// on the node that gets the request or, with [`cluster_wide`](Self::cluster_wide), on every
/// node.
#[derive(Debug, Clone)]
pub struct DisableIndexOperation {
    index_name: String,
    cluster_wide: bool,
}

impl DisableIndexOperation {
    /// An operation disabling the index named `index_name` on one node.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
            cluster_wide: false,
        }
    }

    /// Port of `DisableIndexOperation(indexName, clusterWide)`.
    pub fn cluster_wide(mut self, cluster_wide: bool) -> Self {
        self.cluster_wide = cluster_wide;
        self
    }
}

impl MaintenanceOperation for DisableIndexOperation {
    type Command = DisableIndexCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(DisableIndexCommand::new(state_path(
            "disable",
            &self.index_name,
            self.cluster_wide,
        )))
    }
}

void_command! {
    /// `POST /databases/{database}/admin/indexes/disable?name=…&clusterWide=…` (C#'s
    /// `DisableIndexOperation.DisableIndexCommand`, a Raft command).
    DisableIndexCommand, http::Method::POST, raft = true
}

fn state_path(action: &str, index_name: &str, cluster_wide: bool) -> String {
    // C# formats the bool as True or False.
    format!(
        "/admin/indexes/{action}?name={}&clusterWide={}",
        escape_data_string(index_name),
        if cluster_wide { "True" } else { "False" }
    )
}
