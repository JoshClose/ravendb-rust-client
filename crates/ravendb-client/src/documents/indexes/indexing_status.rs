//! Port of `Raven.Client/Documents/Indexes/IndexingStatus.cs`.

use super::IndexRunningStatus;
use crate::http::server_node::null_as_default;
use serde::Deserialize;

/// Port of `IndexingStatus`: whether indexing runs in the database and for each index, from
/// [`GetIndexingStatusOperation`](crate::documents::operations::indexes::GetIndexingStatusOperation).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexingStatus {
    /// Port of `Status`: the database's indexing status.
    #[serde(default)]
    pub status: IndexRunningStatus,
    /// Port of `Indexes`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub indexes: Vec<IndexStatus>,
}

/// Port of `IndexingStatus.IndexStatus`: the status of one index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexStatus {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Status`.
    #[serde(default)]
    pub status: IndexRunningStatus,
}
