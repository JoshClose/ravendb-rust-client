//! Port of `AsyncRawDocumentQuery<T>` (with `RawDocumentQuery<T>`, merged) and
//! `IAsyncRawDocumentQuery`/`IRawDocumentQuery`: a query given as RQL text.

use super::abstract_document_query::AbstractDocumentQuery;
use super::document::Document;
use super::query_result_mode::{Projected, QueryResultMode, Tracked};
use super::stream::{
    StreamResults, TimeSeriesStreamResults, stream_entities, stream_projections, stream_query_into,
    stream_time_series,
};
use super::{Lazy, QueryStatistics};
use crate::documents::queries::parameters::to_parameter;
use crate::documents::queries::time_series::TimeSeriesQueryStreamResult;
use crate::documents::queries::timings::QueryTimings;
use crate::documents::queries::{IndexQuery, ProjectionBehavior, QueryOperator, QueryResult};
use crate::exceptions::{Error, Result};
use futures_util::future::BoxFuture;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;
use std::time::Duration;
use tokio::io::AsyncWrite;

/// Port of `IAsyncRawDocumentQuery<T>`: an RQL query with parameters, from
/// [`DocumentSession::raw_query`](super::DocumentSession::raw_query).
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let users = session
///     .raw_query::<serde_json::Value>("from Users where Age > $age")
///     .add_parameter("age", 30)
///     .await?;
/// # Ok(())
/// # }
/// ```
#[must_use = "a query does nothing until it is awaited"]
pub struct RawDocumentQuery<'s, T, M = Tracked> {
    inner: AbstractDocumentQuery<'s>,
    _marker: PhantomData<fn() -> (T, M)>,
}

impl<T, M> fmt::Debug for RawDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl<T, M> fmt::Display for RawDocumentQuery<'_, T, M> {
    /// Port of `ToString()`: the RQL text, with the paging this builder added.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl<'s, T, M> RawDocumentQuery<'s, T, M> {
    pub(crate) fn new(mut inner: AbstractDocumentQuery<'s>, query: String) -> Self {
        inner.apply(|q| q.raw_query(query));
        Self {
            inner,
            _marker: PhantomData,
        }
    }

    /// Port of `Skip`.
    pub fn skip(mut self, count: i64) -> Self {
        self.inner.skip(count);
        self
    }

    /// Port of `Take`.
    pub fn take(mut self, count: i64) -> Self {
        self.inner.take(count);
        self
    }

    /// Port of `AddParameter`: sets `$name`.
    pub fn add_parameter(mut self, name: impl AsRef<str>, value: impl Serialize) -> Self {
        let value = to_parameter(&value);
        self.inner.apply(|q| q.add_parameter(name.as_ref(), value?));
        self
    }

    /// Port of `WaitForNonStaleResults(waitTimeout)`.
    pub fn wait_for_non_stale_results(mut self, timeout: Option<Duration>) -> Self {
        self.inner.wait_for_non_stale_results(timeout);
        self
    }

    /// Port of `Statistics(out QueryStatistics)`.
    pub fn statistics(mut self, stats: &'s mut QueryStatistics) -> Self {
        self.inner.statistics(stats);
        self
    }

    /// Port of `Timings(out QueryTimings)`.
    pub fn timings(mut self, timings: &'s mut QueryTimings) -> Self {
        self.inner.include_timings(timings);
        self
    }

    /// Port of `NoTracking`.
    pub fn no_tracking(mut self) -> Self {
        self.inner.no_tracking();
        self
    }

    /// Port of `NoCaching`.
    pub fn no_caching(mut self) -> Self {
        self.inner.no_caching();
        self
    }

    /// Port of `Projection(projectionBehavior)`.
    pub fn projection(mut self, behavior: ProjectionBehavior) -> Self {
        self.inner.projection(behavior);
        self
    }

    /// Port of `WithTag` (RavenDB 7.2): a label of your choosing that the server gets with
    /// the query, in the `tag` query-string parameter. A blank tag fails the query.
    pub fn with_tag(mut self, tag: impl AsRef<str>) -> Self {
        self.inner.apply(|q| q.with_tag(tag.as_ref()));
        self
    }

    /// Port of `UsingDefaultOperator` (fails: a raw query has no conditions to combine).
    pub fn using_default_operator(mut self, operator: QueryOperator) -> Self {
        self.inner.apply(|q| q.using_default_operator(operator));
        self
    }

    /// Port of `BeforeQueryExecuted`.
    pub fn before_query_executed(
        mut self,
        action: impl FnMut(&mut IndexQuery) + Send + 's,
    ) -> Self {
        self.inner.before_query_executed.push(Box::new(action));
        self
    }

    /// Port of `AfterQueryExecuted`.
    pub fn after_query_executed(mut self, action: impl FnMut(&QueryResult) + Send + 's) -> Self {
        self.inner.after_query_executed.push(Box::new(action));
        self
    }

    /// Port of `AfterStreamExecuted`: `action` sees each raw result of `stream()` before it
    /// is converted. It is `'static` because the stream outlives the query's borrows.
    /// Queries that aren't streamed don't run it, and neither does `stream_into`.
    pub fn after_stream_executed(
        mut self,
        action: impl FnMut(&serde_json::Value) + Send + 'static,
    ) -> Self {
        self.inner.after_stream_executed.push(Box::new(action));
        self
    }

    /// Returns the results as untracked `P` values (for projections, map-reduce results
    /// and anything else that isn't an entity).
    pub fn as_projection<P>(self) -> RawDocumentQuery<'s, P, Projected> {
        RawDocumentQuery {
            inner: self.inner,
            _marker: PhantomData,
        }
    }

    /// The query as it would be sent.
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Port of `GetQueryResultAsync`.
    pub async fn query_result(self) -> Result<QueryResult> {
        Ok(self.inner.execute(None).await?.query_result())
    }

    /// Port of `CountAsync`.
    pub async fn count(self) -> Result<i32> {
        let total = self.long_count().await?;
        i32::try_from(total).map_err(|_| {
            Error::invalid_operation(format!(
                "Number of results is {total} which is greater than Int32.MaxValue. Please use LongCountAsync() method instead of CountAsync()."
            ))
        })
    }

    /// Port of `LongCountAsync`.
    pub async fn long_count(mut self) -> Result<i64> {
        self.inner.take(0);
        Ok(self.inner.execute(None).await?.total_results())
    }

    /// Port of `CountLazilyAsync`: see [`DocumentQuery::count_lazily`](super::DocumentQuery::count_lazily).
    pub fn count_lazily(self) -> Lazy<i32> {
        self.inner.count_lazily()
    }

    /// Port of `LongCountLazilyAsync`.
    pub fn long_count_lazily(self) -> Lazy<i64> {
        self.inner.long_count_lazily()
    }

    /// Port of `ExecuteAggregationAsync` (`AsyncAggregationRawDocumentQuery`): runs a raw
    /// facet query (`select facet(...)`), returning one result per facet, by name.
    pub async fn execute_aggregation(
        self,
    ) -> Result<std::collections::HashMap<String, crate::documents::queries::facets::FacetResult>>
    {
        self.inner.execute_aggregation().await
    }
}

impl<'s, T, M: QueryResultMode<T>> RawDocumentQuery<'s, T, M> {
    /// Port of `ToListAsync`.
    pub async fn to_list(self) -> Result<Vec<M::Item>> {
        self.inner.execute(None).await?.complete::<T, M>()
    }

    /// Port of `FirstAsync`.
    pub async fn first(self) -> Result<M::Item> {
        self.inner
            .execute(Some(1))
            .await?
            .complete::<T, M>()?
            .into_iter()
            .next()
            .ok_or_else(|| Error::invalid_operation("Sequence contains no elements"))
    }

    /// Port of `FirstOrDefaultAsync`.
    pub async fn first_or_none(self) -> Result<Option<M::Item>> {
        Ok(self
            .inner
            .execute(Some(1))
            .await?
            .complete::<T, M>()?
            .into_iter()
            .next())
    }

    /// Port of `SingleAsync`.
    pub async fn single(self) -> Result<M::Item> {
        let mut results = self
            .inner
            .execute(Some(2))
            .await?
            .complete::<T, M>()?
            .into_iter();
        match (results.next(), results.next()) {
            (Some(item), None) => Ok(item),
            (None, _) => Err(Error::invalid_operation("Sequence contains no elements")),
            (Some(_), Some(_)) => Err(Error::invalid_operation(
                "Sequence contains more than one element",
            )),
        }
    }

    /// Port of `SingleOrDefaultAsync`.
    pub async fn single_or_none(self) -> Result<Option<M::Item>> {
        let mut results = self
            .inner
            .execute(Some(2))
            .await?
            .complete::<T, M>()?
            .into_iter();
        match (results.next(), results.next()) {
            (Some(_), Some(_)) => Err(Error::invalid_operation(
                "Sequence contains more than one element",
            )),
            (item, _) => Ok(item),
        }
    }

    /// Port of `LazilyAsync()`: see [`DocumentQuery::lazily`](super::DocumentQuery::lazily),
    /// which also says why out parameters and `after_query_executed` callbacks make a lazy
    /// query fail.
    pub fn lazily(self) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
    {
        self.inner.lazily::<T, M>(None)
    }

    /// Port of `LazilyAsync(onEval)`.
    pub fn lazily_with<F>(self, on_eval: F) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
        F: FnOnce(&[M::Item]) + Send + 'static,
    {
        self.inner
            .lazily::<T, M>(Some(Box::new(move |items: &Vec<M::Item>| on_eval(items))))
    }

    /// Port of `AnyAsync`.
    pub async fn any(mut self) -> Result<bool> {
        self.inner.take(0);
        Ok(self.inner.execute(None).await?.total_results() > 0)
    }
}

/// Streaming.
impl<'s, T: Document> RawDocumentQuery<'s, T, Tracked> {
    /// Port of `Advanced.StreamAsync(rawQuery)`: see
    /// [`DocumentQuery::stream`](super::DocumentQuery::stream).
    pub async fn stream(self) -> Result<StreamResults<T>> {
        stream_entities(self.inner.into_stream_parts()?).await
    }
}

impl<'s, P: DeserializeOwned + Send + 'static> RawDocumentQuery<'s, P, Projected> {
    /// Port of `Advanced.StreamAsync(rawQuery)` for a projection: see
    /// [`DocumentQuery::stream`](super::DocumentQuery::stream).
    pub async fn stream(self) -> Result<StreamResults<P>> {
        stream_projections(self.inner.into_stream_parts()?).await
    }
}

impl<'s, R: TimeSeriesQueryStreamResult> RawDocumentQuery<'s, R, Projected> {
    /// Port of `Advanced.StreamAsync(rawQuery)` for a time-series query
    /// (`from Users select timeseries(from HeartRates)`): streams a
    /// [`TimeSeriesStreamResult`](crate::documents::commands::TimeSeriesStreamResult) per
    /// document, whose entries are read from the response one by one. See
    /// [`DocumentQuery::stream_time_series`](super::DocumentQuery::stream_time_series).
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # #[derive(Debug, serde::Serialize, serde::Deserialize, Document)]
    /// # struct User { id: Option<String> }
    /// use futures_util::TryStreamExt;
    /// use ravendb_client::documents::queries::time_series::TimeSeriesAggregationResult;
    ///
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let mut results = session
    ///     .raw_query::<User>(
    ///         "from Users select timeseries(from HeartRates group by '1 hour' select max())",
    ///     )
    ///     .as_projection::<TimeSeriesAggregationResult>()
    ///     .stream_time_series()
    ///     .await?;
    /// while let Some(mut result) = results.try_next().await? {
    ///     while let Some(range) = result.entries.try_next().await? {
    ///         println!("{:?} {}: {:?}", result.id, range.from, range.max);
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    pub async fn stream_time_series(self) -> Result<TimeSeriesStreamResults<R>> {
        stream_time_series(self.inner.into_stream_parts()?).await
    }
}

impl<'s, T, M> RawDocumentQuery<'s, T, M> {
    /// Port of `Advanced.StreamIntoAsync(rawQuery, output)`: see
    /// [`DocumentQuery::stream_into`](super::DocumentQuery::stream_into).
    pub async fn stream_into<W>(self, output: &mut W) -> Result<()>
    where
        W: AsyncWrite + Unpin + Send + ?Sized,
    {
        stream_query_into(self.inner.into_stream_into_parts()?, output).await
    }
}

impl<'s, T: 's, M: QueryResultMode<T>> IntoFuture for RawDocumentQuery<'s, T, M> {
    type Output = Result<Vec<M::Item>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.to_list())
    }
}
