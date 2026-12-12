//! Port of `Raven.Client.Documents.Queries.Explanation`: why the index scored each result as
//! it did.

use serde::Serialize;
use std::collections::HashMap;

/// Port of `ExplanationOptions`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ExplanationOptions {
    /// Port of `GroupKey`: for map-reduce queries, the field that identifies a result.
    pub group_key: Option<String>,
}

impl ExplanationOptions {
    /// No options.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `GroupKey`.
    #[must_use]
    pub fn group_key(mut self, group_key: impl Into<String>) -> Self {
        self.group_key = Some(group_key.into());
        self
    }
}

/// Port of `Explanations`: the score explanations of a query's results, filled in when the
/// query runs.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Explanations {
    explanations: HashMap<String, Vec<String>>,
}

impl Explanations {
    /// An empty set, to pass to
    /// [`DocumentQuery::include_explanations`](crate::documents::session::DocumentQuery::include_explanations).
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `GetExplanations`: the explanations for the result `key` (its document id,
    /// or its group key for map-reduce).
    pub fn explanations(&self, key: &str) -> Option<&[String]> {
        self.explanations.get(key).map(Vec::as_slice)
    }

    /// Port of `Update`.
    pub(crate) fn update(&mut self, explanations: Option<&HashMap<String, Vec<String>>>) {
        self.explanations = explanations.cloned().unwrap_or_default();
    }
}
