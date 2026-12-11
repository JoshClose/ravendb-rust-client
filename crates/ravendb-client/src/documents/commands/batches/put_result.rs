//! Port of `Raven.Client/Documents/Commands/Batches/PutResult.cs`.

use serde::Deserialize;

/// The result of a PUT.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PutResult {
    /// The id of the stored document.
    pub id: String,
    /// The document's change vector after the PUT.
    #[serde(default)]
    pub change_vector: Option<String>,
}
