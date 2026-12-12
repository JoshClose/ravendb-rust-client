//! Port of `AsyncDocumentQuery.Facets.cs` and `AsyncAggregationDocumentQuery.cs`
//! (`IAsyncAggregationDocumentQuery<T>`): aggregation (faceted) queries.

use super::Lazy;
use super::abstract_document_query::AbstractDocumentQuery;
use super::document_query::DocumentQuery;
use super::query_result_mode::Tracked;
use crate::documents::queries::IndexQuery;
use crate::documents::queries::facets::{FacetBase, FacetBuilder, FacetResult};
use crate::exceptions::Result;
use futures_util::future::BoxFuture;
use std::collections::HashMap;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;

impl<'s, T, M> DocumentQuery<'s, T, M> {
    /// Port of `AggregateBy(Action<IFacetBuilder<T>>)`: turns the query into an aggregation
    /// query with the facet `builder` makes.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let facets = session
    ///     .query_index::<serde_json::Value>("Orders/Totals")
    ///     .aggregate_by(|f| f.by_field("Region").sum_on("Total").with_display_name("Regions"))
    ///     .await?;
    /// for value in &facets["Regions"].values {
    ///     println!("{value}");
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub fn aggregate_by(
        self,
        builder: impl FnOnce(FacetBuilder) -> FacetBuilder,
    ) -> AggregationDocumentQuery<'s, T, M> {
        AggregationDocumentQuery::new(self).and_aggregate_by(builder)
    }

    /// Port of `AggregateBy(FacetBase)`: turns the query into an aggregation query with
    /// `facet`.
    pub fn aggregate_by_facet(
        self,
        facet: impl Into<FacetBase>,
    ) -> AggregationDocumentQuery<'s, T, M> {
        AggregationDocumentQuery::new(self).and_aggregate_by_facet(facet)
    }

    /// Port of `AggregateBy(IEnumerable<FacetBase>)`: turns the query into an aggregation
    /// query with `facets`.
    pub fn aggregate_by_facets(
        self,
        facets: impl IntoIterator<Item = impl Into<FacetBase>>,
    ) -> AggregationDocumentQuery<'s, T, M> {
        let mut query = AggregationDocumentQuery::new(self);
        for facet in facets {
            query = query.and_aggregate_by_facet(facet);
        }
        query
    }

    /// Port of `AggregateUsing(facetSetupDocumentId)`: turns the query into an aggregation
    /// query with the facets of a stored
    /// [`FacetSetup`](crate::documents::queries::facets::FacetSetup) document
    /// (`facet(id('facets/1'))`).
    pub fn aggregate_using(
        mut self,
        facet_setup_document_id: impl AsRef<str>,
    ) -> AggregationDocumentQuery<'s, T, M> {
        let id = facet_setup_document_id.as_ref();
        self.inner_mut().apply(|q| q.aggregate_using(id));
        AggregationDocumentQuery::new(self)
    }

    /// Port of `ExecuteAggregationAsync`: runs a query whose facets were added already (with
    /// [`DocumentQuery::aggregate_by`] and friends), as an aggregation query.
    pub async fn execute_aggregation(self) -> Result<HashMap<String, FacetResult>> {
        self.inner.execute_aggregation().await
    }
}

/// Port of `IAsyncAggregationDocumentQuery<T>`: a query that returns facet results (one
/// [`FacetResult`] per facet, by name) when awaited.
///
/// Get one from [`DocumentQuery::aggregate_by`] (or [`aggregate_by_facet`](DocumentQuery::aggregate_by_facet),
/// [`aggregate_by_facets`](DocumentQuery::aggregate_by_facets),
/// [`aggregate_using`](DocumentQuery::aggregate_using)).
#[must_use = "a query does nothing until it is awaited"]
pub struct AggregationDocumentQuery<'s, T, M = Tracked> {
    inner: AbstractDocumentQuery<'s>,
    _marker: PhantomData<fn() -> (T, M)>,
}

impl<'s, T, M> AggregationDocumentQuery<'s, T, M> {
    fn new(query: DocumentQuery<'s, T, M>) -> Self {
        Self {
            inner: query.inner,
            _marker: PhantomData,
        }
    }

    /// Port of `AndAggregateBy(Action<IFacetBuilder<T>>)`: adds the facet `builder` makes.
    pub fn and_aggregate_by(mut self, builder: impl FnOnce(FacetBuilder) -> FacetBuilder) -> Self {
        let facet = builder(FacetBuilder::new()).build();
        self.inner.apply(|q| q.aggregate_by(&facet?));
        self
    }

    /// Port of `AndAggregateBy(FacetBase)`: adds `facet`.
    pub fn and_aggregate_by_facet(mut self, facet: impl Into<FacetBase>) -> Self {
        let facet = facet.into();
        self.inner.apply(|q| q.aggregate_by(&facet));
        self
    }

    /// Port of `GetIndexQuery()`: the query as it will be sent (a builder error, if any).
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Port of `ExecuteLazyAsync()`: the facet results, fetched when the [`Lazy`] is first
    /// asked for its value, in one request with the session's other lazy operations. As
    /// with [`DocumentQuery::lazily`], a query with out parameters or
    /// `after_query_executed` callbacks fails.
    pub fn execute_lazy(self) -> Lazy<HashMap<String, FacetResult>> {
        self.inner.execute_aggregation_lazy(None)
    }

    /// Port of `ExecuteLazyAsync(onEval)`: as [`execute_lazy`](Self::execute_lazy), running
    /// `on_eval` with the results once they arrive.
    pub fn execute_lazy_with<F>(self, on_eval: F) -> Lazy<HashMap<String, FacetResult>>
    where
        F: FnOnce(&HashMap<String, FacetResult>) + Send + 'static,
    {
        self.inner.execute_aggregation_lazy(Some(Box::new(on_eval)))
    }

    /// Port of `ExecuteAsync`: runs the query. Awaiting the query does the same.
    pub async fn execute(self) -> Result<HashMap<String, FacetResult>> {
        self.inner.execute_aggregation().await
    }
}

impl<T, M> fmt::Debug for AggregationDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl<T, M> fmt::Display for AggregationDocumentQuery<'_, T, M> {
    /// Port of `ToString()`: the RQL text of the query.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl<'s, T: 's, M: 's> IntoFuture for AggregationDocumentQuery<'s, T, M> {
    type Output = Result<HashMap<String, FacetResult>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.execute())
    }
}
