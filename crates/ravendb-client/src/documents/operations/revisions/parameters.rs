//! Port of `RevisionsOperationParameters.cs` and `RevisionsOperationContinuationParameters.cs`
//! (`Raven.Client.Documents.Operations.Revisions`).
//!
//! `RevisionsOperationParameters.Resolve` and `Validate` are used only by the server and are
//! not ported.

use serde::Serialize;
use std::collections::BTreeMap;

/// Port of `RevisionsOperationContinuationParameters`: where a previous run of a revisions
/// operation (enforce configuration, adopt orphaned) stopped, so a new run can resume.
///
/// Fill it from the previous run's result: [`start_from_etags`](Self::start_from_etags) from
/// `last_processed_etags`, [`etag_barriers`](Self::etag_barriers) from `etag_barriers_used`
/// and [`node_tags`](Self::node_tags) from `node_tags`. Etags belong to one node, so a resumed
/// run must go to the same node; the operation sends it there when `node_tags` names one for
/// the database. Every map is keyed by database name (a shard's name, such as `db$0`, on a
/// sharded database).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RevisionsOperationContinuationParameters {
    /// Port of `StartFromEtags`: the etag to resume from, by database.
    pub start_from_etags: Option<BTreeMap<String, i64>>,
    /// Port of `EtagBarriers`: the etag barrier of the previous run, by database.
    pub etag_barriers: Option<BTreeMap<String, i64>>,
    /// Port of `NodeTags`: the node that ran the previous run, by database.
    pub node_tags: Option<BTreeMap<String, String>>,
}

impl RevisionsOperationContinuationParameters {
    /// Empty: nothing to resume from.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`start_from_etags`](Self::start_from_etags).
    #[must_use]
    pub fn start_from_etags(mut self, etags: BTreeMap<String, i64>) -> Self {
        self.start_from_etags = Some(etags);
        self
    }

    /// Sets [`etag_barriers`](Self::etag_barriers).
    #[must_use]
    pub fn etag_barriers(mut self, etags: BTreeMap<String, i64>) -> Self {
        self.etag_barriers = Some(etags);
        self
    }

    /// Sets [`node_tags`](Self::node_tags).
    #[must_use]
    pub fn node_tags(mut self, node_tags: BTreeMap<String, String>) -> Self {
        self.node_tags = Some(node_tags);
        self
    }
}

/// Port of `RevisionsOperationParameters`: the collections a revisions operation covers and
/// where to resume it. These are also the parameters of
/// [`AdoptOrphanedRevisionsOperation`](super::AdoptOrphanedRevisionsOperation) (C#'s
/// `AdoptOrphanedRevisionsOperation.Parameters` adds nothing).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RevisionsOperationParameters {
    /// Port of `Collections`: the collections to process. `None` processes all of them.
    pub collections: Option<Vec<String>>,
    /// Port of `ContinuationParameters`: where a previous run stopped.
    pub continuation_parameters: Option<RevisionsOperationContinuationParameters>,
}

impl RevisionsOperationParameters {
    /// All collections, from the start.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets [`collections`](Self::collections).
    #[must_use]
    pub fn collections<I, S>(mut self, collections: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.collections = Some(collections.into_iter().map(Into::into).collect());
        self
    }

    /// Sets [`continuation_parameters`](Self::continuation_parameters).
    #[must_use]
    pub fn continuation_parameters(
        mut self,
        parameters: RevisionsOperationContinuationParameters,
    ) -> Self {
        self.continuation_parameters = Some(parameters);
        self
    }

    /// Port of `GetNodeTag`: the node a resumed run must go to for `database`.
    pub fn node_tag(&self, database: &str) -> Option<&str> {
        node_tag(self.continuation_parameters.as_ref(), database)
    }
}

/// Port of `RevisionsOperationParameters.GetNodeTag`.
pub(super) fn node_tag<'a>(
    continuation: Option<&'a RevisionsOperationContinuationParameters>,
    database: &str,
) -> Option<&'a str> {
    continuation?
        .node_tags
        .as_ref()?
        .get(database)
        .map(String::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_the_node_of_a_database() {
        let parameters = RevisionsOperationParameters::new()
            .collections(["Users"])
            .continuation_parameters(
                RevisionsOperationContinuationParameters::new()
                    .node_tags(BTreeMap::from([("db".to_owned(), "B".to_owned())])),
            );
        assert_eq!(parameters.node_tag("db"), Some("B"));
        assert_eq!(parameters.node_tag("other"), None);
        assert_eq!(RevisionsOperationParameters::new().node_tag("db"), None);
        let no_tags = RevisionsOperationParameters::new()
            .continuation_parameters(RevisionsOperationContinuationParameters::new());
        assert_eq!(no_tags.node_tag("db"), None);
    }
}
