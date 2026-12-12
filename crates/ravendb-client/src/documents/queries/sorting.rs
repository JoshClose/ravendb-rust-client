//! Port of `Raven.Client.Documents.Queries.Sorting`: custom sorters, C# classes the server
//! compiles and queries use through
//! [`DocumentQuery::order_by_sorter`](crate::documents::session::DocumentQuery::order_by_sorter).
//! The server-wide sorter operations are in
//! [`server_wide::operations::sorters`](crate::server_wide::operations::sorters).

use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};

/// Port of `SorterDefinition`: a custom sorter's name and C# source code.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct SorterDefinition {
    /// Port of `Name`: the name queries use.
    pub name: Option<String>,
    /// Port of `Code`: the C# source code of the sorter.
    pub code: Option<String>,
}

impl SorterDefinition {
    /// A sorter named `name` with this C# source code.
    pub fn new(name: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            code: Some(code.into()),
        }
    }

    /// Port of `Validate` (run before deploying a sorter): a sorter needs a name and code.
    pub fn validate(&self) -> Result<()> {
        let blank = |value: &Option<String>| value.as_deref().is_none_or(|v| v.trim().is_empty());
        if blank(&self.name) {
            return Err(Error::invalid_argument("Sorter must have a 'Name' field."));
        }
        if blank(&self.code) {
            return Err(Error::invalid_argument("Sorter must have a 'Code' field."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn serializes_and_validates_like_csharp() {
        let sorter = SorterDefinition::new("MySorter", "public class MySorter {}");
        assert_eq!(
            serde_json::to_value(&sorter).unwrap(),
            json!({ "Name": "MySorter", "Code": "public class MySorter {}" })
        );
        assert!(sorter.validate().is_ok());
        assert!(SorterDefinition::default().validate().is_err());
        assert!(SorterDefinition::new("x", " ").validate().is_err());
    }
}
