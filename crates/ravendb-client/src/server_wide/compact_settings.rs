//! Port of `Raven.Client/ServerWide/CompactSettings.cs`.

use serde::Serialize;

/// What [`CompactDatabaseOperation`](super::operations::CompactDatabaseOperation) compacts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CompactSettings {
    /// Port of `DatabaseName`.
    pub database_name: String,
    /// Port of `Documents`: compact the documents storage.
    pub documents: bool,
    /// Port of `Indexes`: the indexes to compact.
    pub indexes: Option<Vec<String>>,
    /// Port of `SkipOptimizeIndexes`.
    pub skip_optimize_indexes: bool,
}

impl CompactSettings {
    /// Settings for `database_name` that compact nothing yet.
    pub fn new(database_name: impl Into<String>) -> Self {
        Self {
            database_name: database_name.into(),
            ..Self::default()
        }
    }

    /// Sets [`documents`](Self::documents).
    #[must_use]
    pub fn documents(mut self, documents: bool) -> Self {
        self.documents = documents;
        self
    }

    /// Sets [`indexes`](Self::indexes).
    #[must_use]
    pub fn indexes<I, S>(mut self, indexes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.indexes = Some(indexes.into_iter().map(Into::into).collect());
        self
    }

    /// Sets [`skip_optimize_indexes`](Self::skip_optimize_indexes).
    #[must_use]
    pub fn skip_optimize_indexes(mut self, skip: bool) -> Self {
        self.skip_optimize_indexes = skip;
        self
    }
}
