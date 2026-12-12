//! Port of `Raven.Client.Documents.Indexes.Analysis`: `AnalyzerDefinition.cs`.
//!
//! The operations that put and delete analyzers are in
//! [`documents::operations::analyzers`](crate::documents::operations::analyzers).

use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};

/// Port of `AnalyzerDefinition`: a custom Lucene analyzer, as C# source code compiled by
/// the server.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AnalyzerDefinition {
    /// Port of `Name`: the name indexes use in
    /// [`IndexFieldOptions::analyzer`](super::IndexFieldOptions::analyzer).
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Code`: the C# source of the analyzer class.
    #[serde(default)]
    pub code: Option<String>,
}

impl AnalyzerDefinition {
    /// An analyzer named `name` with the C# source `code`.
    pub fn new(name: impl Into<String>, code: impl Into<String>) -> Self {
        Self {
            name: Some(name.into()),
            code: Some(code.into()),
        }
    }

    /// Port of the internal `Validate`: the name and code must be set.
    pub fn validate(&self) -> Result<()> {
        if self.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
            return Err(Error::invalid_argument(
                "Analyzer must have a 'Name' field.",
            ));
        }
        if self.code.as_deref().is_none_or(|c| c.trim().is_empty()) {
            return Err(Error::invalid_argument(
                "Analyzer must have a 'Code' field.",
            ));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_like_csharp_and_validates() {
        let analyzer = AnalyzerDefinition::new("MyAnalyzer", "public class MyAnalyzer { }");
        assert_eq!(
            serde_json::to_string(&analyzer).unwrap(),
            r#"{"Name":"MyAnalyzer","Code":"public class MyAnalyzer { }"}"#
        );
        assert!(analyzer.validate().is_ok());
        let error = AnalyzerDefinition::default().validate().unwrap_err();
        assert_eq!(error.to_string(), "Analyzer must have a 'Name' field.");
        let error = AnalyzerDefinition {
            code: Some(" ".into()),
            ..analyzer
        }
        .validate()
        .unwrap_err();
        assert_eq!(error.to_string(), "Analyzer must have a 'Code' field.");
    }
}
