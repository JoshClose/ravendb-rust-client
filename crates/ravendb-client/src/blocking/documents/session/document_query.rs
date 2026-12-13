//! The blocking query builders: [`DocumentQuery`], [`GroupByDocumentQuery`],
//! [`AggregationDocumentQuery`] and [`SuggestionDocumentQuery`].
//!
//! They wrap the async builders: the option methods are the same (forwarded), and the
//! terminal methods (`to_list`, `first`, `single`, `count`, `any`, `execute`, `stream`) run
//! the query and block until it returns.

use super::Lazy;
use super::stream::{StreamResults, SyncWriter, TimeSeriesStreamResults};
use crate::blocking::forward_builder;
use crate::blocking::runtime::Runtime;
use crate::documents::indexes::spatial::{SpatialRelation, SpatialUnits};
use crate::documents::queries::explanation::{ExplanationOptions, Explanations};
use crate::documents::queries::facets::{FacetBase, FacetBuilder, FacetResult};
use crate::documents::queries::highlighting::{HighlightingOptions, Highlightings};
use crate::documents::queries::more_like_this::{MoreLikeThisBase, MoreLikeThisBuilder};
use crate::documents::queries::spatial::{
    DynamicSpatialField, SpatialCriteria, SpatialCriteriaFactory,
};
use crate::documents::queries::suggestions::{SuggestionBase, SuggestionBuilder, SuggestionResult};
use crate::documents::queries::time_series::TimeSeriesQueryStreamResult;
use crate::documents::queries::timings::QueryTimings;
use crate::documents::queries::vector::{VectorSearchField, VectorSearchOptions};
use crate::documents::queries::{
    FieldPath, GroupBy, IndexQuery, ProjectionBehavior, QueryData, QueryOperator, QueryResult,
    SearchOperator,
};
use crate::documents::session::querying::sharding::QueryShardedContextBuilder;
use crate::documents::session::{
    AggregationDocumentQuery as AsyncAggregationDocumentQuery, Document,
    DocumentQuery as AsyncDocumentQuery, DocumentQueryCustomization, FilterFactory,
    GroupByDocumentQuery as AsyncGroupByDocumentQuery, GroupByField, IncludeBuilder, MethodCall,
    NullsOrdering, OrderingType, Projected, QueryResultMode, QueryStatistics,
    SuggestionDocumentQuery as AsyncSuggestionDocumentQuery, Tracked, WhereParams,
};
use crate::exceptions::Result;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::collections::HashMap;
use std::fmt;
use std::io;
use std::time::Duration;

/// The blocking form of [`crate::documents::session::DocumentQuery`]: a query built with
/// the same methods, run by its terminal methods ([`to_list`](Self::to_list),
/// [`first`](Self::first), [`single`](Self::single), [`count`](Self::count),
/// [`any`](Self::any), [`stream`](Self::stream)).
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String, age: u32 }
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let adults = session
///     .query::<User>()
///     .where_greater_than_or_equal("Age", 18)
///     .order_by("Name")
///     .take(10)
///     .to_list()?;
/// # Ok(()) }
/// ```
#[must_use = "a query does nothing until a terminal method runs it"]
pub struct DocumentQuery<'s, T, M = Tracked> {
    inner: AsyncDocumentQuery<'s, T, M>,
    runtime: &'s Runtime,
}

impl<T, M> fmt::Debug for DocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T, M> fmt::Display for DocumentQuery<'_, T, M> {
    /// The RQL, as the async query's `Display` writes it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl<'s, T, M> DocumentQuery<'s, T, M> {
    pub(crate) fn new(inner: AsyncDocumentQuery<'s, T, M>, runtime: &'s Runtime) -> Self {
        Self { inner, runtime }
    }

    fn map<U, N>(
        self,
        f: impl FnOnce(AsyncDocumentQuery<'s, T, M>) -> AsyncDocumentQuery<'s, U, N>,
    ) -> DocumentQuery<'s, U, N> {
        DocumentQuery::new(f(self.inner), self.runtime)
    }

    forward_builder!(AsyncDocumentQuery {
        fn where_equals(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_equals_exact(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_equals_method(field: impl Into<FieldPath>, method: impl Into<MethodCall>);
        fn where_equals_params(params: WhereParams);
        fn where_not_equals(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_not_equals_exact(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_not_equals_method(field: impl Into<FieldPath>, method: impl Into<MethodCall>);
        fn where_not_equals_params(params: WhereParams);
        fn where_in<I, V>(field: impl Into<FieldPath>, values: I)
            where [I: IntoIterator<Item = V>, V: Serialize];
        fn where_in_exact<I, V>(field: impl Into<FieldPath>, values: I)
            where [I: IntoIterator<Item = V>, V: Serialize];
        fn where_starts_with(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_starts_with_exact(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_ends_with(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_ends_with_exact(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_between(field: impl Into<FieldPath>, start: impl Serialize, end: impl Serialize);
        fn where_between_exact(
            field: impl Into<FieldPath>,
            start: impl Serialize,
            end: impl Serialize,
        );
        fn where_greater_than(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_greater_than_or_equal(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_less_than(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_less_than_or_equal(field: impl Into<FieldPath>, value: impl Serialize);
        fn where_greater_than_method(field: impl Into<FieldPath>, method: impl Into<MethodCall>);
        fn where_greater_than_or_equal_method(
            field: impl Into<FieldPath>,
            method: impl Into<MethodCall>,
        );
        fn where_less_than_method(field: impl Into<FieldPath>, method: impl Into<MethodCall>);
        fn where_less_than_or_equal_method(
            field: impl Into<FieldPath>,
            method: impl Into<MethodCall>,
        );
        fn vector_search<F>(field: F, value: impl Into<F::Value>) where [F: VectorSearchField];
        fn vector_search_with<F>(
            field: F,
            value: impl Into<F::Value>,
            options: VectorSearchOptions,
        ) where [F: VectorSearchField];
        fn where_exists(field: impl Into<FieldPath>);
        fn where_regex(field: impl Into<FieldPath>, pattern: impl AsRef<str>);
        fn where_lucene(field: impl Into<FieldPath>, where_clause: impl AsRef<str>);
        fn where_lucene_exact(field: impl Into<FieldPath>, where_clause: impl AsRef<str>);
        fn contains_any<I, V>(field: impl Into<FieldPath>, values: I)
            where [I: IntoIterator<Item = V>, V: Serialize];
        fn contains_all<I, V>(field: impl Into<FieldPath>, values: I)
            where [I: IntoIterator<Item = V>, V: Serialize];
        fn search(field: impl Into<FieldPath>, search_terms: impl AsRef<str>);
        fn search_with(
            field: impl Into<FieldPath>,
            search_terms: impl AsRef<str>,
            operator: SearchOperator,
        );
        fn boost(boost: f64);
        fn fuzzy(fuzzy: f64);
        fn proximity(proximity: i32);
        fn and_also();
        fn and_also_wrapping_previous();
        fn or_else();
        #[allow(clippy::should_implement_trait)]
        fn not();
        fn open_subclause();
        fn close_subclause();
        fn intersect();
        fn using_default_operator(operator: QueryOperator);
        fn order_by(field: impl Into<FieldPath>);
        fn order_by_with(field: impl Into<FieldPath>, ordering: OrderingType);
        fn order_by_sorter(field: impl Into<FieldPath>, sorter_name: impl AsRef<str>);
        fn order_by_descending(field: impl Into<FieldPath>);
        fn order_by_descending_with(field: impl Into<FieldPath>, ordering: OrderingType);
        fn order_by_descending_sorter(field: impl Into<FieldPath>, sorter_name: impl AsRef<str>);
        fn nulls(nulls: NullsOrdering);
        fn order_by_score();
        fn order_by_score_descending();
        fn random_ordering();
        fn random_ordering_with_seed(seed: impl AsRef<str>);
        fn skip(count: i64);
        fn take(count: i64);
        fn distinct();
        fn include(path: impl Into<FieldPath>);
        fn with_includes(includes: IncludeBuilder);
        fn statistics(stats: &'s mut QueryStatistics);
        fn timings(timings: &'s mut QueryTimings);
        fn include_explanations(explanations: &'s mut Explanations);
        fn include_explanations_with(
            options: &ExplanationOptions,
            explanations: &'s mut Explanations,
        );
        fn highlight(
            field: impl Into<FieldPath>,
            fragment_length: i32,
            fragment_count: i32,
            highlightings: &'s mut Highlightings,
        );
        fn highlight_with(
            field: impl Into<FieldPath>,
            fragment_length: i32,
            fragment_count: i32,
            options: &HighlightingOptions,
            highlightings: &'s mut Highlightings,
        );
        fn no_tracking();
        fn no_caching();
        fn with_tag(tag: impl AsRef<str>);
        fn wait_for_non_stale_results(timeout: Option<Duration>);
        fn projection(behavior: ProjectionBehavior);
        fn before_query_executed(action: impl FnMut(&mut IndexQuery) + Send + 's);
        fn after_query_executed(action: impl FnMut(&QueryResult) + Send + 's);
        fn after_stream_executed(action: impl FnMut(&serde_json::Value) + Send + 'static);
        fn customize(customize: impl FnOnce(&mut DocumentQueryCustomization<'_, 's>));
        fn add_parameter(name: impl AsRef<str>, value: impl Serialize);
        fn shard_context(builder: impl FnOnce(&mut QueryShardedContextBuilder));
        fn filter(builder: impl FnOnce(&mut FilterFactory<'_, 's>));
        fn filter_with_limit(limit: i32, builder: impl FnOnce(&mut FilterFactory<'_, 's>));
        fn more_like_this(builder: impl FnOnce(&mut MoreLikeThisBuilder<'s, T, M>));
        fn more_like_this_base(more_like_this: MoreLikeThisBase);
        fn spatial(
            field: impl Into<FieldPath>,
            clause: impl FnOnce(&SpatialCriteriaFactory) -> SpatialCriteria,
        );
        fn spatial_dynamic(
            field: DynamicSpatialField,
            clause: impl FnOnce(&SpatialCriteriaFactory) -> SpatialCriteria,
        );
        fn within_radius_of(field: impl Into<FieldPath>, radius: f64, latitude: f64, longitude: f64);
        fn within_radius_of_with(
            field: impl Into<FieldPath>,
            radius: f64,
            latitude: f64,
            longitude: f64,
            radius_units: Option<SpatialUnits>,
            distance_error_pct: f64,
        );
        fn relates_to_shape(
            field: impl Into<FieldPath>,
            shape_wkt: impl AsRef<str>,
            relation: SpatialRelation,
        );
        fn relates_to_shape_with(
            field: impl Into<FieldPath>,
            shape_wkt: impl AsRef<str>,
            relation: SpatialRelation,
            units: Option<SpatialUnits>,
            distance_error_pct: f64,
        );
        fn order_by_distance(field: impl Into<FieldPath>, latitude: f64, longitude: f64);
        fn order_by_distance_rounded(
            field: impl Into<FieldPath>,
            latitude: f64,
            longitude: f64,
            round_factor: f64,
        );
        fn order_by_distance_wkt(field: impl Into<FieldPath>, shape_wkt: impl AsRef<str>);
        fn order_by_distance_wkt_rounded(
            field: impl Into<FieldPath>,
            shape_wkt: impl AsRef<str>,
            round_factor: f64,
        );
        fn order_by_distance_dynamic(field: DynamicSpatialField, latitude: f64, longitude: f64);
        fn order_by_distance_dynamic_wkt(field: DynamicSpatialField, shape_wkt: impl AsRef<str>);
        fn order_by_distance_descending(field: impl Into<FieldPath>, latitude: f64, longitude: f64);
        fn order_by_distance_descending_rounded(
            field: impl Into<FieldPath>,
            latitude: f64,
            longitude: f64,
            round_factor: f64,
        );
        fn order_by_distance_descending_wkt(field: impl Into<FieldPath>, shape_wkt: impl AsRef<str>);
        fn order_by_distance_descending_wkt_rounded(
            field: impl Into<FieldPath>,
            shape_wkt: impl AsRef<str>,
            round_factor: f64,
        );
        fn order_by_distance_descending_dynamic(
            field: DynamicSpatialField,
            latitude: f64,
            longitude: f64,
        );
        fn order_by_distance_descending_dynamic_wkt(
            field: DynamicSpatialField,
            shape_wkt: impl AsRef<str>,
        );
    });

    /// Same as [`group_by`](AsyncDocumentQuery::group_by) in the async API.
    pub fn group_by<I, F>(self, fields: I) -> GroupByDocumentQuery<'s, T, M>
    where
        I: IntoIterator<Item = F>,
        F: Into<GroupBy>,
    {
        GroupByDocumentQuery {
            inner: self.inner.group_by(fields),
            runtime: self.runtime,
        }
    }

    /// Same as [`select_fields`](AsyncDocumentQuery::select_fields) in the async API.
    pub fn select_fields<P: DeserializeOwned>(
        self,
        fields: impl IntoIterator<Item = impl Into<FieldPath>>,
    ) -> DocumentQuery<'s, P, Projected> {
        self.map(|q| q.select_fields(fields))
    }

    /// Same as [`select_fields_with`](AsyncDocumentQuery::select_fields_with) in the async API.
    pub fn select_fields_with<P: DeserializeOwned>(
        self,
        query_data: QueryData,
    ) -> DocumentQuery<'s, P, Projected> {
        self.map(|q| q.select_fields_with(query_data))
    }

    /// Same as [`project_into`](AsyncDocumentQuery::project_into) in the async API.
    pub fn project_into<P: DeserializeOwned>(self) -> DocumentQuery<'s, P, Projected> {
        self.map(AsyncDocumentQuery::project_into)
    }

    /// Same as [`select_time_series`](AsyncDocumentQuery::select_time_series) in the async API.
    pub fn select_time_series<R: DeserializeOwned>(
        self,
        time_series_query: impl AsRef<str>,
    ) -> DocumentQuery<'s, R, Projected> {
        self.map(|q| q.select_time_series(time_series_query))
    }

    /// Same as [`as_projection`](AsyncDocumentQuery::as_projection) in the async API.
    pub fn as_projection<P>(self) -> DocumentQuery<'s, P, Projected> {
        self.map(AsyncDocumentQuery::as_projection)
    }

    /// Same as [`of_type`](AsyncDocumentQuery::of_type) in the async API.
    pub fn of_type<R>(self) -> DocumentQuery<'s, R, M> {
        self.map(AsyncDocumentQuery::of_type)
    }

    /// Same as [`aggregate_by`](AsyncDocumentQuery::aggregate_by) in the async API.
    pub fn aggregate_by(
        self,
        builder: impl FnOnce(FacetBuilder) -> FacetBuilder,
    ) -> AggregationDocumentQuery<'s, T, M> {
        AggregationDocumentQuery {
            inner: self.inner.aggregate_by(builder),
            runtime: self.runtime,
        }
    }

    /// Same as [`aggregate_by_facet`](AsyncDocumentQuery::aggregate_by_facet) in the async API.
    pub fn aggregate_by_facet(
        self,
        facet: impl Into<FacetBase>,
    ) -> AggregationDocumentQuery<'s, T, M> {
        AggregationDocumentQuery {
            inner: self.inner.aggregate_by_facet(facet),
            runtime: self.runtime,
        }
    }

    /// Same as [`aggregate_by_facets`](AsyncDocumentQuery::aggregate_by_facets) in the async
    /// API.
    pub fn aggregate_by_facets(
        self,
        facets: impl IntoIterator<Item = impl Into<FacetBase>>,
    ) -> AggregationDocumentQuery<'s, T, M> {
        AggregationDocumentQuery {
            inner: self.inner.aggregate_by_facets(facets),
            runtime: self.runtime,
        }
    }

    /// Same as [`aggregate_using`](AsyncDocumentQuery::aggregate_using) in the async API.
    pub fn aggregate_using(
        self,
        facet_setup_document_id: impl AsRef<str>,
    ) -> AggregationDocumentQuery<'s, T, M> {
        AggregationDocumentQuery {
            inner: self.inner.aggregate_using(facet_setup_document_id),
            runtime: self.runtime,
        }
    }

    /// Same as [`suggest_using`](AsyncDocumentQuery::suggest_using) in the async API.
    pub fn suggest_using(
        self,
        builder: impl FnOnce(SuggestionBuilder) -> SuggestionBuilder,
    ) -> SuggestionDocumentQuery<'s, T, M> {
        SuggestionDocumentQuery {
            inner: self.inner.suggest_using(builder),
            runtime: self.runtime,
        }
    }

    /// Same as [`suggest_using_suggestion`](AsyncDocumentQuery::suggest_using_suggestion) in
    /// the async API.
    pub fn suggest_using_suggestion(
        self,
        suggestion: impl Into<SuggestionBase>,
    ) -> SuggestionDocumentQuery<'s, T, M> {
        SuggestionDocumentQuery {
            inner: self.inner.suggest_using_suggestion(suggestion),
            runtime: self.runtime,
        }
    }

    /// Same as [`index_query`](AsyncDocumentQuery::index_query) in the async API: the
    /// query as it will be sent (or the first error the builder recorded).
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Same as [`is_distinct`](AsyncDocumentQuery::is_distinct) in the async API.
    pub fn is_distinct(&self) -> bool {
        self.inner.is_distinct()
    }

    /// Same as [`index_name`](AsyncDocumentQuery::index_name) in the async API.
    pub fn index_name(&self) -> Option<&str> {
        self.inner.index_name()
    }

    /// Same as [`collection_name`](AsyncDocumentQuery::collection_name) in the async API.
    pub fn collection_name(&self) -> Option<&str> {
        self.inner.collection_name()
    }

    /// Same as [`query_result`](AsyncDocumentQuery::query_result) in the async API: runs the
    /// query and returns the server's raw result.
    pub fn query_result(self) -> Result<QueryResult> {
        self.runtime.block_on(self.inner.query_result())
    }

    /// Same as [`count`](AsyncDocumentQuery::count) in the async API: runs the query for its
    /// number of results.
    pub fn count(self) -> Result<i32> {
        self.runtime.block_on(self.inner.count())
    }

    /// Same as [`long_count`](AsyncDocumentQuery::long_count) in the async API.
    pub fn long_count(self) -> Result<i64> {
        self.runtime.block_on(self.inner.long_count())
    }

    /// Same as [`count_lazily`](AsyncDocumentQuery::count_lazily) in the async API.
    pub fn count_lazily(self) -> Lazy<i32> {
        Lazy::new(self.inner.count_lazily())
    }

    /// Same as [`long_count_lazily`](AsyncDocumentQuery::long_count_lazily) in the async API.
    pub fn long_count_lazily(self) -> Lazy<i64> {
        Lazy::new(self.inner.long_count_lazily())
    }

    /// Same as [`execute_aggregation`](AsyncDocumentQuery::execute_aggregation) in the async
    /// API: runs a facet query written with `select facet(…)`.
    pub fn execute_aggregation(self) -> Result<HashMap<String, FacetResult>> {
        self.runtime.block_on(self.inner.execute_aggregation())
    }

    /// Same as [`stream_into`](AsyncDocumentQuery::stream_into) in the async API: writes the
    /// server's response (JSON) to `output` while it arrives.
    pub fn stream_into<W>(self, output: &mut W) -> Result<()>
    where
        W: io::Write + Send + ?Sized,
    {
        let mut output = SyncWriter::new(output);
        self.runtime.block_on(self.inner.stream_into(&mut output))
    }
}

impl<'s, T, M: QueryResultMode<T>> DocumentQuery<'s, T, M> {
    /// Same as [`to_list`](AsyncDocumentQuery::to_list) in the async API: runs the query
    /// (tracked [`Doc`](crate::Doc)s, or plain values for projections).
    pub fn to_list(self) -> Result<Vec<M::Item>> {
        self.runtime.block_on(self.inner.to_list())
    }

    /// Same as [`first`](AsyncDocumentQuery::first) in the async API.
    pub fn first(self) -> Result<M::Item> {
        self.runtime.block_on(self.inner.first())
    }

    /// Same as [`first_or_none`](AsyncDocumentQuery::first_or_none) in the async API.
    pub fn first_or_none(self) -> Result<Option<M::Item>> {
        self.runtime.block_on(self.inner.first_or_none())
    }

    /// Same as [`single`](AsyncDocumentQuery::single) in the async API.
    pub fn single(self) -> Result<M::Item> {
        self.runtime.block_on(self.inner.single())
    }

    /// Same as [`single_or_none`](AsyncDocumentQuery::single_or_none) in the async API.
    pub fn single_or_none(self) -> Result<Option<M::Item>> {
        self.runtime.block_on(self.inner.single_or_none())
    }

    /// Same as [`any`](AsyncDocumentQuery::any) in the async API.
    pub fn any(self) -> Result<bool> {
        self.runtime.block_on(self.inner.any())
    }

    /// Same as [`lazily`](AsyncDocumentQuery::lazily) in the async API: the results, when the
    /// session's lazy operations run.
    pub fn lazily(self) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
    {
        Lazy::new(self.inner.lazily())
    }

    /// Same as [`lazily_with`](AsyncDocumentQuery::lazily_with) in the async API.
    pub fn lazily_with<F>(self, on_eval: F) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
        F: FnOnce(&[M::Item]) + Send + 'static,
    {
        Lazy::new(self.inner.lazily_with(on_eval))
    }
}

impl<T: Document> DocumentQuery<'_, T, Tracked> {
    /// Same as [`stream`](AsyncDocumentQuery::stream) in the async API: the results as an
    /// [`Iterator`], read while the response arrives (not tracked).
    pub fn stream(self) -> Result<StreamResults<T>> {
        let results = self.runtime.block_on(self.inner.stream())?;
        Ok(StreamResults::new(results, self.runtime.clone()))
    }
}

impl<P: DeserializeOwned + Send + 'static> DocumentQuery<'_, P, Projected> {
    /// Same as [`stream`](AsyncDocumentQuery::stream) in the async API, for projections.
    pub fn stream(self) -> Result<StreamResults<P>> {
        let results = self.runtime.block_on(self.inner.stream())?;
        Ok(StreamResults::new(results, self.runtime.clone()))
    }
}

impl<R: TimeSeriesQueryStreamResult> DocumentQuery<'_, R, Projected> {
    /// Same as [`stream_time_series`](AsyncDocumentQuery::stream_time_series) in the async API: the
    /// results of a time-series query as an [`Iterator`], each with its entries as an
    /// [`Iterator`] read from the response one by one.
    pub fn stream_time_series(self) -> Result<TimeSeriesStreamResults<R>> {
        let results = self.runtime.block_on(self.inner.stream_time_series())?;
        Ok(TimeSeriesStreamResults::new(results, self.runtime.clone()))
    }
}

/// The blocking form of [`crate::documents::session::GroupByDocumentQuery`]: from
/// [`DocumentQuery::group_by`]; a selection (`select_sum`, `select_count`) returns to the
/// query.
#[must_use = "a query does nothing until a terminal method runs it"]
pub struct GroupByDocumentQuery<'s, T, M> {
    inner: AsyncGroupByDocumentQuery<'s, T, M>,
    runtime: &'s Runtime,
}

impl<T, M> fmt::Debug for GroupByDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<'s, T, M> GroupByDocumentQuery<'s, T, M> {
    forward_builder!(AsyncGroupByDocumentQuery {
        fn select_key(field: impl Into<FieldPath>);
        fn select_key_as(field: Option<&str>, projected_name: impl Into<String>);
        fn select_whole_key();
        fn filter(builder: impl FnOnce(&mut FilterFactory<'_, 's>));
        fn filter_with_limit(limit: i32, builder: impl FnOnce(&mut FilterFactory<'_, 's>));
    });

    /// Same as [`select_sum`](AsyncGroupByDocumentQuery::select_sum) in the async API.
    pub fn select_sum<I, F>(self, fields: I) -> DocumentQuery<'s, T, M>
    where
        I: IntoIterator<Item = F>,
        F: Into<GroupByField>,
    {
        DocumentQuery::new(self.inner.select_sum(fields), self.runtime)
    }

    /// Same as [`select_count`](AsyncGroupByDocumentQuery::select_count) in the async API.
    pub fn select_count(self) -> DocumentQuery<'s, T, M> {
        DocumentQuery::new(self.inner.select_count(), self.runtime)
    }

    /// Same as [`select_count_as`](AsyncGroupByDocumentQuery::select_count_as) in the async
    /// API.
    pub fn select_count_as(self, projected_name: impl Into<String>) -> DocumentQuery<'s, T, M> {
        DocumentQuery::new(self.inner.select_count_as(projected_name), self.runtime)
    }
}

/// The blocking form of [`crate::documents::session::AggregationDocumentQuery`]: a facet
/// query, from [`DocumentQuery::aggregate_by`]; run it with [`execute`](Self::execute).
#[must_use = "a query does nothing until it is executed"]
pub struct AggregationDocumentQuery<'s, T, M> {
    inner: AsyncAggregationDocumentQuery<'s, T, M>,
    runtime: &'s Runtime,
}

impl<T, M> fmt::Debug for AggregationDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T, M> fmt::Display for AggregationDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl<T, M> AggregationDocumentQuery<'_, T, M> {
    forward_builder!(AsyncAggregationDocumentQuery {
        fn and_aggregate_by(builder: impl FnOnce(FacetBuilder) -> FacetBuilder);
        fn and_aggregate_by_facet(facet: impl Into<FacetBase>);
    });

    /// Same as [`index_query`](AsyncAggregationDocumentQuery::index_query) in the async API.
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Same as [`execute_lazy`](AsyncAggregationDocumentQuery::execute_lazy) in the async API.
    pub fn execute_lazy(self) -> Lazy<HashMap<String, FacetResult>> {
        Lazy::new(self.inner.execute_lazy())
    }

    /// Same as [`execute_lazy_with`](AsyncAggregationDocumentQuery::execute_lazy_with) in the
    /// async API.
    pub fn execute_lazy_with<F>(self, on_eval: F) -> Lazy<HashMap<String, FacetResult>>
    where
        F: FnOnce(&HashMap<String, FacetResult>) + Send + 'static,
    {
        Lazy::new(self.inner.execute_lazy_with(on_eval))
    }

    /// Same as [`execute`](AsyncAggregationDocumentQuery::execute) in the async API (and
    /// awaiting the async query): runs the query for its facet results, by facet name.
    pub fn execute(self) -> Result<HashMap<String, FacetResult>> {
        self.runtime.block_on(self.inner.execute())
    }
}

/// The blocking form of [`crate::documents::session::SuggestionDocumentQuery`]: a
/// suggestion query, from [`DocumentQuery::suggest_using`]; run it with
/// [`execute`](Self::execute).
#[must_use = "a query does nothing until it is executed"]
pub struct SuggestionDocumentQuery<'s, T, M> {
    inner: AsyncSuggestionDocumentQuery<'s, T, M>,
    runtime: &'s Runtime,
}

impl<T, M> fmt::Debug for SuggestionDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.inner, f)
    }
}

impl<T, M> fmt::Display for SuggestionDocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

impl<T, M> SuggestionDocumentQuery<'_, T, M> {
    forward_builder!(AsyncSuggestionDocumentQuery {
        fn and_suggest_using(builder: impl FnOnce(SuggestionBuilder) -> SuggestionBuilder);
        fn and_suggest_using_suggestion(suggestion: impl Into<SuggestionBase>);
    });

    /// Same as [`index_query`](AsyncSuggestionDocumentQuery::index_query) in the async API.
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Same as [`execute_lazy`](AsyncSuggestionDocumentQuery::execute_lazy) in the async API.
    pub fn execute_lazy(self) -> Lazy<HashMap<String, SuggestionResult>> {
        Lazy::new(self.inner.execute_lazy())
    }

    /// Same as [`execute_lazy_with`](AsyncSuggestionDocumentQuery::execute_lazy_with) in the
    /// async API.
    pub fn execute_lazy_with<F>(self, on_eval: F) -> Lazy<HashMap<String, SuggestionResult>>
    where
        F: FnOnce(&HashMap<String, SuggestionResult>) + Send + 'static,
    {
        Lazy::new(self.inner.execute_lazy_with(on_eval))
    }

    /// Same as [`execute`](AsyncSuggestionDocumentQuery::execute) in the async API: runs the
    /// query for its suggestions, by field.
    pub fn execute(self) -> Result<HashMap<String, SuggestionResult>> {
        self.runtime.block_on(self.inner.execute())
    }
}
