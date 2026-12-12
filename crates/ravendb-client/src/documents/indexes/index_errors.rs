//! Port of `Raven.Client/Documents/Indexes/IndexErrors.cs` and `IndexingError.cs`.

use crate::http::server_node::null_as_default;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::fmt;

/// Port of `IndexErrors`: the errors of one index, from
/// [`GetIndexErrorsOperation`](crate::documents::operations::indexes::GetIndexErrorsOperation).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexErrors {
    /// Port of `Name`: the index name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Errors`.
    #[serde(default, deserialize_with = "null_as_default")]
    pub errors: Vec<IndexingError>,
}

/// Port of `IndexingError`: one failure to index a document.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexingError {
    /// Port of `Error`: the error message.
    #[serde(default)]
    pub error: Option<String>,
    /// Port of `Timestamp`.
    #[serde(with = "crate::serde::date_time")]
    pub timestamp: DateTime<Utc>,
    /// Port of `Document`: the id of the document that failed.
    #[serde(default)]
    pub document: Option<String>,
    /// Port of `Action`: what the index was doing (`Map`, `Reduce`, …).
    #[serde(default)]
    pub action: Option<String>,
}

/// C#'s `ToString`.
impl fmt::Display for IndexingError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "Error: {}, Document: {}, Action: {}",
            self.error.as_deref().unwrap_or_default(),
            self.document.as_deref().unwrap_or_default(),
            self.action.as_deref().unwrap_or_default()
        )
    }
}
