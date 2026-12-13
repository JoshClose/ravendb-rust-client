//! Port of `IDocumentQueryCustomization` (implemented by `AbstractDocumentQuery` in C#).

use super::AdvancedSessionOperations;
use super::abstract_document_query::AbstractDocumentQuery;
use crate::documents::queries::timings::QueryTimings;
use crate::documents::queries::{IndexQuery, ProjectionBehavior, QueryResult};
use std::fmt;
use std::time::Duration;

/// Port of `IDocumentQueryCustomization`: the settings
/// [`DocumentQuery::customize`](super::DocumentQuery::customize) changes, and the ones a
/// [`BeforeQueryEvent`](super::BeforeQueryEvent) handler may change
/// ([`DocumentStore::on_before_query`](crate::DocumentStore::on_before_query)).
pub struct DocumentQueryCustomization<'q, 's> {
    query: &'q mut AbstractDocumentQuery<'s>,
}

impl fmt::Debug for DocumentQueryCustomization<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentQueryCustomization")
            .finish_non_exhaustive()
    }
}

impl<'q, 's> DocumentQueryCustomization<'q, 's> {
    pub(crate) fn new(query: &'q mut AbstractDocumentQuery<'s>) -> Self {
        Self { query }
    }

    /// The session the query runs in (C#'s `BeforeQueryEventArgs.Session`).
    pub(crate) fn session(&self) -> &AdvancedSessionOperations {
        self.query.session
    }

    /// Port of `BeforeQueryExecuted`.
    pub fn before_query_executed(
        &mut self,
        action: impl FnMut(&mut IndexQuery) + Send + 's,
    ) -> &mut Self {
        self.query.before_query_executed.push(Box::new(action));
        self
    }

    /// Port of `AfterQueryExecuted`.
    pub fn after_query_executed(
        &mut self,
        action: impl FnMut(&QueryResult) + Send + 's,
    ) -> &mut Self {
        self.query.after_query_executed.push(Box::new(action));
        self
    }

    /// Port of `AfterStreamExecuted`: see
    /// [`DocumentQuery::after_stream_executed`](super::DocumentQuery::after_stream_executed).
    pub fn after_stream_executed(
        &mut self,
        action: impl FnMut(&serde_json::Value) + Send + 'static,
    ) -> &mut Self {
        self.query.after_stream_executed.push(Box::new(action));
        self
    }

    /// Port of `NoTracking`.
    pub fn no_tracking(&mut self) -> &mut Self {
        self.query.no_tracking();
        self
    }

    /// Port of `NoCaching`.
    pub fn no_caching(&mut self) -> &mut Self {
        self.query.no_caching();
        self
    }

    /// Port of `Timings(out QueryTimings)`.
    pub fn timings(&mut self, timings: &'s mut QueryTimings) -> &mut Self {
        self.query.include_timings(timings);
        self
    }

    /// Port of `RandomOrdering()`.
    pub fn random_ordering(&mut self) -> &mut Self {
        self.query.apply(|q| q.random_ordering(None));
        self
    }

    /// Port of `RandomOrdering(seed)`.
    pub fn random_ordering_with_seed(&mut self, seed: &str) -> &mut Self {
        self.query.apply(|q| q.random_ordering(Some(seed)));
        self
    }

    /// Port of `WaitForNonStaleResults(waitTimeout)`.
    pub fn wait_for_non_stale_results(&mut self, timeout: Option<Duration>) -> &mut Self {
        self.query.wait_for_non_stale_results(timeout);
        self
    }

    /// Port of `Projection(projectionBehavior)`.
    pub fn projection(&mut self, behavior: ProjectionBehavior) -> &mut Self {
        self.query.projection(behavior);
        self
    }

    /// Port of `WithTag` (RavenDB 7.2): a label of your choosing, sent with the query. A blank
    /// tag fails the query.
    pub fn with_tag(&mut self, tag: &str) -> &mut Self {
        self.query.apply(|q| q.with_tag(tag));
        self
    }
}
