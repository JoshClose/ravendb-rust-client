//! Port of `Raven.Client/Documents/Indexes/PutIndexResult.cs`.

use serde::{Deserialize, Serialize};

/// Port of `PutIndexResult`: one index created or updated by
/// [`PutIndexesOperation`](crate::documents::operations::indexes::PutIndexesOperation).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PutIndexResult {
    /// Port of `Index`: the index name.
    #[serde(default)]
    pub index: Option<String>,
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
}
