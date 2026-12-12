//! Port of `Raven.Client.Documents.Queries.Sorting`: `SorterDefinition.cs`.
//!
//! The server-wide sorter operations are in
//! [`server_wide::operations::sorters`](crate::server_wide::operations::sorters); the
//! database-level ones (`Documents/Operations/Sorters`) and the sorting parts of queries come
//! with Phase 3.

use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};

/// Port of `SorterDefinition`: a custom Lucene sorter, as C# source code compiled by the
/// server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct SorterDefinition {
    /// Port of `Name`: the name queries use in `order by custom(field, 'name')`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Code`: the C# source of the sorter class.
    #[serde(default)]
    pub code: Option<String>,
}

impl SorterDefinition {
    /// A sorter named `name` with the C# source `code`.
    pub fn new(name: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            code: Some(code.into()),
        }
    }

    /// Port of the internal `Validate`: the name and code must be set.
    pub fn validate(&self) -> Result<()> {
        if self.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
            return Err(Error::invalid_argument("Sorter must have a 'Name' field."));
        }
        if self.code.as_deref().is_none_or(|c| c.trim().is_empty()) {
            return Err(Error::invalid_argument("Sorter must have a 'Code' field."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_like_csharp_and_validates() {
        let sorter = SorterDefinition::new("MySorter", "public class MySorter { }");
        assert_eq!(
            serde_json::to_string(&sorter).unwrap(),
            r#"{"Name":"MySorter","Code":"public class MySorter { }"}"#
        );
        assert!(sorter.validate().is_ok());
        assert!(SorterDefinition::default().validate().is_err());
        assert!(
            SorterDefinition {
                code: Some("  ".into()),
                ..SorterDefinition::new("MySorter", "")
            }
            .validate()
            .is_err()
        );
        let read: SorterDefinition =
            serde_json::from_str(r#"{"Name":"MySorter","Code":null}"#).unwrap();
        assert_eq!(read.name.as_deref(), Some("MySorter"));
        assert_eq!(read.code, None);
    }
}
