//! Ports of the small query enums: `QueryOperator`, `SearchOperator`, `ProjectionBehavior`
//! and `GroupByMethod`.

use serde::{Deserialize, Serialize};

/// Port of `QueryOperator`: how consecutive `where` conditions combine when no
/// `and_also`/`or_else` is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum QueryOperator {
    /// `And` (the default).
    #[default]
    And,
    /// `Or`.
    Or,
}

/// Port of `SearchOperator`: whether a full-text search needs all terms or any of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum SearchOperator {
    /// `Or`: any term matches (the default).
    #[default]
    Or,
    /// `And`: every term must match.
    And,
}

/// Port of `ProjectionBehavior`: where the server takes projected fields from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum ProjectionBehavior {
    /// `Default`: the index when the field is stored there, otherwise the document.
    #[default]
    Default,
    /// `FromIndex`: the index, or `null` when the field isn't stored.
    FromIndex,
    /// `FromIndexOrThrow`: the index, failing when the field isn't stored.
    FromIndexOrThrow,
    /// `FromDocument`: the document.
    FromDocument,
    /// `FromDocumentOrThrow`: the document, failing when it has no such field.
    FromDocumentOrThrow,
}

impl ProjectionBehavior {
    /// The C# name.
    pub fn as_str(&self) -> &'static str {
        match self {
            ProjectionBehavior::Default => "Default",
            ProjectionBehavior::FromIndex => "FromIndex",
            ProjectionBehavior::FromIndexOrThrow => "FromIndexOrThrow",
            ProjectionBehavior::FromDocument => "FromDocument",
            ProjectionBehavior::FromDocumentOrThrow => "FromDocumentOrThrow",
        }
    }
}

/// Port of `GroupByMethod`: how a `group by` field is written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum GroupByMethod {
    /// `None`: the field itself.
    #[default]
    None,
    /// `Array`: `array(field)`, one group per array item.
    Array,
}
