//! The blocking [`RawDocumentQuery`].

use super::Lazy;
use super::stream::{StreamResults, SyncWriter, TimeSeriesStreamResults};
use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::queries::facets::FacetResult;
use crate::documents::queries::time_series::TimeSeriesQueryStreamResult;
use crate::documents::queries::timings::QueryTimings;
use crate::documents::queries::{IndexQuery, ProjectionBehavior, QueryOperator, QueryResult};
use crate::documents::session::{
    Document, Projected, QueryResultMode, QueryStatistics,
    RawDocumentQuery as AsyncRawDocumentQuery, Tracked,
};
use crate::exceptions::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::time::Duration;

/// The blocking form of [`crate::documents::session::RawDocumentQuery`]: a query written in
/// RQL, with parameters, run by its terminal methods.
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let johns = session
///     .raw_query::<User>("from Users where Name = $name")
///     .add_parameter("name", "John")
///     .to_list()?;
/// # Ok(()) }
/// ```
#[must_use = "a query does nothing until a terminal method runs it"]
pub struct RawDocumentQuery<'s, T, M = Tracked> {
    inner: AsyncRawDocumentQuery<'s, T, M>,
    runtime: &'s Runtime,
}

impl<T, M> fmt::Debug for RawDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T, M> fmt::Display for RawDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl<'s, T, M> RawDocumentQuery<'s, T, M> {
    pub(crate) fn new(inner: AsyncRawDocumentQuery<'s, T, M>, runtime: &'s Runtime) -> Self {
        Self { inner, runtime }
    }

    forward_builder!(AsyncRawDocumentQuery {
        fn skip(count: i64);
        fn take(count: i64);
        fn add_parameter(name: impl AsRef<str>, value: impl Serialize);
        fn wait_for_non_stale_results(timeout: Option<Duration>);
        fn statistics(stats: &'s mut QueryStatistics);
        fn timings(timings: &'s mut QueryTimings);
        fn no_tracking();
        fn no_caching();
        fn with_tag(tag: impl AsRef<str>);
        fn projection(behavior: ProjectionBehavior);
        fn using_default_operator(operator: QueryOperator);
        fn before_query_executed(action: impl FnMut(&mut IndexQuery) + Send + 's);
        fn after_query_executed(action: impl FnMut(&QueryResult) + Send + 's);
        fn after_stream_executed(action: impl FnMut(&serde_json::Value) + Send + 'static);
    });

    /// Same as [`as_projection`](AsyncRawDocumentQuery::as_projection) in the async API.
    pub fn as_projection<P>(self) -> RawDocumentQuery<'s, P, Projected> {
        RawDocumentQuery::new(self.inner.as_projection(), self.runtime)
    }

    /// Same as [`index_query`](AsyncRawDocumentQuery::index_query) in the async API.
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Same as [`query_result`](AsyncRawDocumentQuery::query_result) in the async API.
    pub fn query_result(self) -> Result<QueryResult> {
        self.runtime.block_on(self.inner.query_result())
    }

    /// Same as [`count`](AsyncRawDocumentQuery::count) in the async API.
    pub fn count(self) -> Result<i32> {
        self.runtime.block_on(self.inner.count())
    }

    /// Same as [`long_count`](AsyncRawDocumentQuery::long_count) in the async API.
    pub fn long_count(self) -> Result<i64> {
        self.runtime.block_on(self.inner.long_count())
    }

    /// Same as [`count_lazily`](AsyncRawDocumentQuery::count_lazily) in the async API.
    pub fn count_lazily(self) -> Lazy<i32> {
        Lazy::new(self.inner.count_lazily())
    }

    /// Same as [`long_count_lazily`](AsyncRawDocumentQuery::long_count_lazily) in the async
    /// API.
    pub fn long_count_lazily(self) -> Lazy<i64> {
        Lazy::new(self.inner.long_count_lazily())
    }

    /// Same as [`execute_aggregation`](AsyncRawDocumentQuery::execute_aggregation) in the async
    /// API: runs a facet query (`select facet(…)`).
    pub fn execute_aggregation(self) -> Result<HashMap<String, FacetResult>> {
        self.runtime.block_on(self.inner.execute_aggregation())
    }

    /// Same as [`stream_into`](AsyncRawDocumentQuery::stream_into) in the async API: writes
    /// the server's response (JSON) to `output` while it arrives.
    pub fn stream_into<W>(self, output: &mut W) -> Result<()>
    where
        W: io::Write + Send + ?Sized,
    {
        let mut output = SyncWriter::new(output);
        self.runtime.block_on(self.inner.stream_into(&mut output))
    }
}

impl<T, M: QueryResultMode<T>> RawDocumentQuery<'_, T, M> {
    /// Same as [`to_list`](AsyncRawDocumentQuery::to_list) in the async API.
    pub fn to_list(self) -> Result<Vec<M::Item>> {
        self.runtime.block_on(self.inner.to_list())
    }

    /// Same as [`first`](AsyncRawDocumentQuery::first) in the async API.
    pub fn first(self) -> Result<M::Item> {
        self.runtime.block_on(self.inner.first())
    }

    /// Same as [`first_or_none`](AsyncRawDocumentQuery::first_or_none) in the async API.
    pub fn first_or_none(self) -> Result<Option<M::Item>> {
        self.runtime.block_on(self.inner.first_or_none())
    }

    /// Same as [`single`](AsyncRawDocumentQuery::single) in the async API.
    pub fn single(self) -> Result<M::Item> {
        self.runtime.block_on(self.inner.single())
    }

    /// Same as [`single_or_none`](AsyncRawDocumentQuery::single_or_none) in the async API.
    pub fn single_or_none(self) -> Result<Option<M::Item>> {
        self.runtime.block_on(self.inner.single_or_none())
    }

    /// Same as [`any`](AsyncRawDocumentQuery::any) in the async API.
    pub fn any(self) -> Result<bool> {
        self.runtime.block_on(self.inner.any())
    }

    /// Same as [`lazily`](AsyncRawDocumentQuery::lazily) in the async API.
    pub fn lazily(self) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
    {
        Lazy::new(self.inner.lazily())
    }

    /// Same as [`lazily_with`](AsyncRawDocumentQuery::lazily_with) in the async API.
    pub fn lazily_with<F>(self, on_eval: F) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
        F: FnOnce(&[M::Item]) + Send + 'static,
    {
        Lazy::new(self.inner.lazily_with(on_eval))
    }
}

impl<T: Document> RawDocumentQuery<'_, T, Tracked> {
    /// Same as [`stream`](AsyncRawDocumentQuery::stream) in the async API: the results as an
    /// [`Iterator`], read while the response arrives (not tracked).
    pub fn stream(self) -> Result<StreamResults<T>> {
        let results = self.runtime.block_on(self.inner.stream())?;
        Ok(StreamResults::new(results, self.runtime.clone()))
    }
}

impl<P: DeserializeOwned + Send + 'static> RawDocumentQuery<'_, P, Projected> {
    /// Same as [`stream`](AsyncRawDocumentQuery::stream) in the async API, for projections.
    pub fn stream(self) -> Result<StreamResults<P>> {
        let results = self.runtime.block_on(self.inner.stream())?;
        Ok(StreamResults::new(results, self.runtime.clone()))
    }
}

impl<R: TimeSeriesQueryStreamResult> RawDocumentQuery<'_, R, Projected> {
    /// Same as [`stream_time_series`](AsyncRawDocumentQuery::stream_time_series) in the async API: the
    /// results of a time-series query as an [`Iterator`], each with its entries as an
    /// [`Iterator`] read from the response one by one.
    pub fn stream_time_series(self) -> Result<TimeSeriesStreamResults<R>> {
        let results = self.runtime.block_on(self.inner.stream_time_series())?;
        Ok(TimeSeriesStreamResults::new(results, self.runtime.clone()))
    }
}
