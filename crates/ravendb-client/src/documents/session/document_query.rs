//! Port of `AsyncDocumentQuery<T>` (with `DocumentQuery<T>`, merged), `IAsyncDocumentQuery`,
//! `IDocumentQueryBase`, `IFilterDocumentQueryBase`, `IQueryBase` and `IFilterFactory`:
//! the typed query builder.

use super::abstract_document_query::{
    AbstractDocumentQuery, ExecutedQuery, WhereParams, WhereValue,
};
use super::document::Document;
use super::document_query_customization::DocumentQueryCustomization;
use super::group_by_document_query::GroupByDocumentQuery;
use super::method_call::MethodCall;
use super::query_result_mode::{Projected, QueryResultMode, Tracked};
use super::stream::{
    StreamResults, TimeSeriesStreamResults, stream_entities, stream_projections, stream_query_into,
    stream_time_series,
};
use super::tokens::WhereOperator;
use super::{Lazy, NullsOrdering, OrderingType, QueryStatistics};
use crate::documents::queries::explanation::{ExplanationOptions, Explanations};
use crate::documents::queries::highlighting::{HighlightingOptions, Highlightings};
use crate::documents::queries::parameters::{ParameterValue, to_parameter};
use crate::documents::queries::time_series::TimeSeriesQueryStreamResult;
use crate::documents::queries::timings::QueryTimings;
use crate::documents::queries::vector::{VectorSearchField, VectorSearchOptions, VectorValue};
use crate::documents::queries::{
    FieldPath, GroupBy, IndexQuery, ProjectionBehavior, QueryData, QueryOperator, QueryResult,
    SearchOperator,
};
use crate::exceptions::{Error, Result};
use futures_util::future::BoxFuture;
use serde::Serialize;
use serde::de::DeserializeOwned;
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;
use std::time::Duration;
use tokio::io::AsyncWrite;

/// Port of `IAsyncDocumentQuery<T>`: a query built method by method, run when awaited.
///
/// Get one from [`DocumentSession::query`](super::DocumentSession::query) (and its
/// variants) or [`AdvancedSessionOperations::document_query`](super::AdvancedSessionOperations::document_query).
/// Field names are anything that converts into a [`FieldPath`]; values are anything
/// serializable. Awaiting the query (or [`to_list`](Self::to_list)) returns its results:
/// tracked [`Doc<T>`](super::Doc) handles for [`Tracked`] queries, plain `T` values for
/// [`Projected`] ones.
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # #[derive(Debug, serde::Serialize, serde::Deserialize, Document)]
/// # struct User { id: Option<String>, name: String, age: i32 }
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let adults = session
///     .query::<User>()
///     .where_greater_than_or_equal("age", 18)
///     .and_also()
///     .where_starts_with("name", "J")
///     .order_by("name")
///     .take(10)
///     .await?;
/// # Ok(())
/// # }
/// ```
///
/// A builder method that C# would reject with an exception (`and_also()` right after
/// `or_else()`, a second `distinct()`, …) keeps the error; the query fails with it when it
/// runs.
#[must_use = "a query does nothing until it is awaited"]
pub struct DocumentQuery<'s, T, M = Tracked> {
    pub(crate) inner: AbstractDocumentQuery<'s>,
    _marker: PhantomData<fn() -> (T, M)>,
}

impl<T, M> fmt::Debug for DocumentQuery<'_, T, M> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.inner.fmt(f)
    }
}

impl<T, M> fmt::Display for DocumentQuery<'_, T, M> {
    /// Port of `ToString()`: the RQL text of the query.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.inner, f)
    }
}

fn values_of<I, V>(values: I) -> Result<ParameterValue>
where
    I: IntoIterator<Item = V>,
    V: Serialize,
{
    values
        .into_iter()
        .map(|value| to_parameter(&value))
        .collect::<Result<Vec<_>>>()
        .map(ParameterValue::Seq)
}

impl<'s, T, M> DocumentQuery<'s, T, M> {
    pub(crate) fn from_inner(inner: AbstractDocumentQuery<'s>) -> Self {
        Self {
            inner,
            _marker: PhantomData,
        }
    }

    fn with(
        mut self,
        operation: impl FnOnce(&mut AbstractDocumentQuery<'s>) -> Result<()>,
    ) -> Self {
        self.inner.apply(operation);
        self
    }

    fn with_value<V: Serialize>(
        self,
        value: &V,
        operation: impl FnOnce(&mut AbstractDocumentQuery<'s>, ParameterValue) -> Result<()>,
    ) -> Self {
        self.with(|q| operation(q, to_parameter(value)?))
    }

    fn retype<R, N>(self) -> DocumentQuery<'s, R, N> {
        DocumentQuery {
            inner: self.inner,
            _marker: PhantomData,
        }
    }

    // ---- where -----------------------------------------------------------------------

    /// Port of `WhereEquals(fieldName, value)`: `field = $p`.
    pub fn where_equals(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        let field = field.into().into_string();
        self.with_value(&value, |q, v| {
            q.where_equals(WhereParams::with_value(field, WhereValue::Value(v)))
        })
    }

    /// Port of `WhereEquals(fieldName, value, exact: true)`: a case-sensitive `exact(field = $p)`.
    pub fn where_equals_exact(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        let field = field.into().into_string();
        self.with_value(&value, |q, v| {
            q.where_equals(WhereParams::with_value(field, WhereValue::Value(v)).exact(true))
        })
    }

    /// Port of `WhereEquals(fieldName, MethodCall)`: `field = cmpxchg($p)`.
    pub fn where_equals_method(
        self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> Self {
        let params = WhereParams::method(field.into().into_string(), method);
        self.with(|q| q.where_equals(params))
    }

    /// Port of `WhereEquals(WhereParams)`.
    pub fn where_equals_params(self, params: WhereParams) -> Self {
        self.with(|q| q.where_equals(params))
    }

    /// Port of `WhereNotEquals(fieldName, value)`: `field != $p`.
    pub fn where_not_equals(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        let field = field.into().into_string();
        self.with_value(&value, |q, v| {
            q.where_not_equals(WhereParams::with_value(field, WhereValue::Value(v)))
        })
    }

    /// Port of `WhereNotEquals(fieldName, value, exact: true)`.
    pub fn where_not_equals_exact(
        self,
        field: impl Into<FieldPath>,
        value: impl Serialize,
    ) -> Self {
        let field = field.into().into_string();
        self.with_value(&value, |q, v| {
            q.where_not_equals(WhereParams::with_value(field, WhereValue::Value(v)).exact(true))
        })
    }

    /// Port of `WhereNotEquals(fieldName, MethodCall)`.
    pub fn where_not_equals_method(
        self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> Self {
        let params = WhereParams::method(field.into().into_string(), method);
        self.with(|q| q.where_not_equals(params))
    }

    /// Port of `WhereNotEquals(WhereParams)`.
    pub fn where_not_equals_params(self, params: WhereParams) -> Self {
        self.with(|q| q.where_not_equals(params))
    }

    /// Port of `WhereIn`: `field in ($p)`.
    pub fn where_in<I, V>(self, field: impl Into<FieldPath>, values: I) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Serialize,
    {
        self.where_in_internal(field, values, false)
    }

    /// Port of `WhereIn(fieldName, values, exact: true)`.
    pub fn where_in_exact<I, V>(self, field: impl Into<FieldPath>, values: I) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Serialize,
    {
        self.where_in_internal(field, values, true)
    }

    fn where_in_internal<I, V>(self, field: impl Into<FieldPath>, values: I, exact: bool) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Serialize,
    {
        let field = field.into();
        let values = values_of(values);
        self.with(|q| q.where_in(field.as_str(), values?, exact))
    }

    /// Port of `WhereStartsWith`: `startsWith(field, $p)`.
    pub fn where_starts_with(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        let field = field.into();
        self.with_value(&value, |q, v| {
            q.where_starts_or_ends_with(true, field.as_str(), v, false)
        })
    }

    /// Port of `WhereStartsWith(fieldName, value, exact: true)`.
    pub fn where_starts_with_exact(
        self,
        field: impl Into<FieldPath>,
        value: impl Serialize,
    ) -> Self {
        let field = field.into();
        self.with_value(&value, |q, v| {
            q.where_starts_or_ends_with(true, field.as_str(), v, true)
        })
    }

    /// Port of `WhereEndsWith`: `endsWith(field, $p)`.
    pub fn where_ends_with(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        let field = field.into();
        self.with_value(&value, |q, v| {
            q.where_starts_or_ends_with(false, field.as_str(), v, false)
        })
    }

    /// Port of `WhereEndsWith(fieldName, value, exact: true)`.
    pub fn where_ends_with_exact(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        let field = field.into();
        self.with_value(&value, |q, v| {
            q.where_starts_or_ends_with(false, field.as_str(), v, true)
        })
    }

    /// Port of `WhereBetween`: `field between $a and $b`. `None` (or any `null`) leaves that
    /// end open.
    pub fn where_between(
        self,
        field: impl Into<FieldPath>,
        start: impl Serialize,
        end: impl Serialize,
    ) -> Self {
        self.where_between_internal(field, &start, &end, false)
    }

    /// Port of `WhereBetween(fieldName, start, end, exact: true)`.
    pub fn where_between_exact(
        self,
        field: impl Into<FieldPath>,
        start: impl Serialize,
        end: impl Serialize,
    ) -> Self {
        self.where_between_internal(field, &start, &end, true)
    }

    fn where_between_internal<A: Serialize, B: Serialize>(
        self,
        field: impl Into<FieldPath>,
        start: &A,
        end: &B,
        exact: bool,
    ) -> Self {
        let field = field.into();
        let start = to_parameter(start);
        let end = to_parameter(end);
        self.with(|q| q.where_between(field.as_str(), start?, end?, exact))
    }

    fn where_compare(
        self,
        operator: WhereOperator,
        field: impl Into<FieldPath>,
        value: &impl Serialize,
    ) -> Self {
        let field = field.into();
        self.with_value(value, |q, v| {
            q.where_compare(operator, field.as_str(), v, false)
        })
    }

    fn where_compare_method(
        self,
        operator: WhereOperator,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> Self {
        let field = field.into();
        let method = method.into();
        self.with(|q| q.where_compare_method(operator, field.as_str(), &method, false))
    }

    /// Port of `WhereGreaterThan(fieldName, MethodCall)` (RavenDB 7.2): `field > now()`,
    /// `field > today()` or `field > cmpxchg($p)`.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # use ravendb_client::documents::session::MethodCall;
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// // where ExpiresAt > now(), evaluated by the server
    /// let current = session
    ///     .query::<serde_json::Value>()
    ///     .where_greater_than_method("ExpiresAt", MethodCall::now())
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn where_greater_than_method(
        self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> Self {
        self.where_compare_method(WhereOperator::GreaterThan, field, method)
    }

    /// Port of `WhereGreaterThanOrEqual(fieldName, MethodCall)` (RavenDB 7.2).
    pub fn where_greater_than_or_equal_method(
        self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> Self {
        self.where_compare_method(WhereOperator::GreaterThanOrEqual, field, method)
    }

    /// Port of `WhereLessThan(fieldName, MethodCall)` (RavenDB 7.2).
    pub fn where_less_than_method(
        self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> Self {
        self.where_compare_method(WhereOperator::LessThan, field, method)
    }

    /// Port of `WhereLessThanOrEqual(fieldName, MethodCall)` (RavenDB 7.2).
    pub fn where_less_than_or_equal_method(
        self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> Self {
        self.where_compare_method(WhereOperator::LessThanOrEqual, field, method)
    }

    /// Port of `VectorSearch(field, value)` (RavenDB 7.2): documents whose embeddings are
    /// close to the value's, `vector.search(field, $p)`. The field's type decides which
    /// values go with it (see [`vector`](crate::documents::queries::vector)).
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// use ravendb_client::documents::queries::vector::{VectorTextField, VectorTextValue};
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// // where vector.search(embedding.text(Description), $p0)
    /// let similar = session
    ///     .query::<serde_json::Value>()
    ///     .vector_search(VectorTextField::new("Description"), "italian food")
    ///     .await?;
    /// // Documents similar to products/1
    /// let more_like_it = session
    ///     .query::<serde_json::Value>()
    ///     .vector_search(
    ///         VectorTextField::new("Description"),
    ///         VectorTextValue::for_document("products/1"),
    ///     )
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// As in C#, no `and` is added before a vector search: put
    /// [`and_also`](Self::and_also) or [`or_else`](Self::or_else) between it and an earlier
    /// condition. A pending [`not`](Self::not) isn't applied to it either.
    pub fn vector_search<F: VectorSearchField>(self, field: F, value: impl Into<F::Value>) -> Self {
        self.vector_search_with(field, value, VectorSearchOptions::default())
    }

    /// Port of `VectorSearch(field, value, minimumSimilarity, numberOfCandidates, isExact)`.
    pub fn vector_search_with<F: VectorSearchField>(
        self,
        field: F,
        value: impl Into<F::Value>,
        options: VectorSearchOptions,
    ) -> Self {
        let field = field.into_field();
        let value: VectorValue = value.into().into();
        self.with(|q| q.vector_search(field, value, options))
    }

    /// Port of `WhereGreaterThan`: `field > $p` (`None` means `*`).
    pub fn where_greater_than(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        self.where_compare(WhereOperator::GreaterThan, field, &value)
    }

    /// Port of `WhereGreaterThanOrEqual`: `field >= $p`.
    pub fn where_greater_than_or_equal(
        self,
        field: impl Into<FieldPath>,
        value: impl Serialize,
    ) -> Self {
        self.where_compare(WhereOperator::GreaterThanOrEqual, field, &value)
    }

    /// Port of `WhereLessThan`: `field < $p` (`None` means `NULL`).
    pub fn where_less_than(self, field: impl Into<FieldPath>, value: impl Serialize) -> Self {
        self.where_compare(WhereOperator::LessThan, field, &value)
    }

    /// Port of `WhereLessThanOrEqual`: `field <= $p`.
    pub fn where_less_than_or_equal(
        self,
        field: impl Into<FieldPath>,
        value: impl Serialize,
    ) -> Self {
        self.where_compare(WhereOperator::LessThanOrEqual, field, &value)
    }

    /// Port of `WhereExists`: `exists(field)`.
    pub fn where_exists(self, field: impl Into<FieldPath>) -> Self {
        let field = field.into();
        self.with(|q| q.where_exists(field.as_str()))
    }

    /// Port of `WhereRegex`: `regex(field, $p)`.
    pub fn where_regex(self, field: impl Into<FieldPath>, pattern: impl AsRef<str>) -> Self {
        let field = field.into();
        self.with(|q| q.where_regex(field.as_str(), pattern.as_ref()))
    }

    /// Port of `WhereLucene`: `lucene(field, $p)`, a raw Lucene clause.
    pub fn where_lucene(self, field: impl Into<FieldPath>, where_clause: impl AsRef<str>) -> Self {
        let field = field.into();
        self.with(|q| q.where_lucene(field.as_str(), where_clause.as_ref(), false))
    }

    /// Port of `WhereLucene(fieldName, whereClause, exact: true)`.
    pub fn where_lucene_exact(
        self,
        field: impl Into<FieldPath>,
        where_clause: impl AsRef<str>,
    ) -> Self {
        let field = field.into();
        self.with(|q| q.where_lucene(field.as_str(), where_clause.as_ref(), true))
    }

    /// Port of `ContainsAny`: `field in ($p)` on a collection field.
    pub fn contains_any<I, V>(self, field: impl Into<FieldPath>, values: I) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Serialize,
    {
        let field = field.into();
        let values = values_of(values);
        self.with(|q| q.contains_any(field.as_str(), values?))
    }

    /// Port of `ContainsAll`: `field all in ($p)`.
    pub fn contains_all<I, V>(self, field: impl Into<FieldPath>, values: I) -> Self
    where
        I: IntoIterator<Item = V>,
        V: Serialize,
    {
        let field = field.into();
        let values = values_of(values);
        self.with(|q| q.contains_all(field.as_str(), values?))
    }

    /// Port of `Search(fieldName, searchTerms)`: full-text search, any term matching.
    pub fn search(self, field: impl Into<FieldPath>, search_terms: impl AsRef<str>) -> Self {
        self.search_with(field, search_terms, SearchOperator::Or)
    }

    /// Port of `Search(fieldName, searchTerms, operator)`.
    pub fn search_with(
        self,
        field: impl Into<FieldPath>,
        search_terms: impl AsRef<str>,
        operator: SearchOperator,
    ) -> Self {
        let field = field.into();
        self.with(|q| q.search(field.as_str(), search_terms.as_ref(), operator))
    }

    /// Port of `Boost`: weighs the previous condition (or subclause) by `boost`.
    pub fn boost(self, boost: f64) -> Self {
        self.with(|q| q.boost(boost))
    }

    /// Port of `Fuzzy`: makes the previous `where_equals` fuzzy (`0.0` to `1.0`).
    pub fn fuzzy(self, fuzzy: f64) -> Self {
        self.with(|q| q.fuzzy(fuzzy))
    }

    /// Port of `Proximity`: the maximum distance between the terms of the previous search.
    pub fn proximity(self, proximity: i32) -> Self {
        self.with(|q| q.proximity(proximity))
    }

    /// Port of `AndAlso()`.
    pub fn and_also(self) -> Self {
        self.with(|q| q.and_also(false))
    }

    /// Port of `AndAlso(wrapPreviousQueryClauses: true)`: wraps the conditions so far in
    /// parentheses before adding `and`.
    pub fn and_also_wrapping_previous(self) -> Self {
        self.with(|q| q.and_also(true))
    }

    /// Port of `OrElse()`.
    pub fn or_else(self) -> Self {
        self.with(AbstractDocumentQuery::or_else)
    }

    /// Port of `Not`: negates the next condition.
    #[allow(clippy::should_implement_trait)] // C#'s name; `!query` would read oddly
    pub fn not(mut self) -> Self {
        self.inner.negate_next();
        self
    }

    /// Port of `OpenSubclause`: `(`.
    pub fn open_subclause(self) -> Self {
        self.with(AbstractDocumentQuery::open_subclause)
    }

    /// Port of `CloseSubclause`: `)`.
    pub fn close_subclause(self) -> Self {
        self.with(AbstractDocumentQuery::close_subclause)
    }

    /// Port of `Intersect`: ends a clause of `intersect(…)`.
    pub fn intersect(self) -> Self {
        self.with(AbstractDocumentQuery::intersect)
    }

    /// Port of `UsingDefaultOperator`: how conditions without `and_also`/`or_else` combine.
    pub fn using_default_operator(self, operator: QueryOperator) -> Self {
        self.with(|q| q.using_default_operator(operator))
    }

    // ---- ordering, paging, distinct --------------------------------------------------

    /// Port of `OrderBy(field)`.
    pub fn order_by(self, field: impl Into<FieldPath>) -> Self {
        self.order_by_with(field, OrderingType::String)
    }

    /// Port of `OrderBy(field, ordering)`.
    pub fn order_by_with(self, field: impl Into<FieldPath>, ordering: OrderingType) -> Self {
        let field = field.into();
        self.with(|q| q.order_by(field.as_str(), ordering, false))
    }

    /// Port of `OrderBy(field, sorterName)`: a custom sorter deployed to the server.
    pub fn order_by_sorter(
        self,
        field: impl Into<FieldPath>,
        sorter_name: impl AsRef<str>,
    ) -> Self {
        let field = field.into();
        self.with(|q| q.order_by_sorter(field.as_str(), sorter_name.as_ref(), false))
    }

    /// Port of `OrderByDescending(field)`.
    pub fn order_by_descending(self, field: impl Into<FieldPath>) -> Self {
        self.order_by_descending_with(field, OrderingType::String)
    }

    /// Port of `OrderByDescending(field, ordering)`.
    pub fn order_by_descending_with(
        self,
        field: impl Into<FieldPath>,
        ordering: OrderingType,
    ) -> Self {
        let field = field.into();
        self.with(|q| q.order_by(field.as_str(), ordering, true))
    }

    /// Port of `OrderByDescending(field, sorterName)`.
    pub fn order_by_descending_sorter(
        self,
        field: impl Into<FieldPath>,
        sorter_name: impl AsRef<str>,
    ) -> Self {
        let field = field.into();
        self.with(|q| q.order_by_sorter(field.as_str(), sorter_name.as_ref(), true))
    }

    /// Port of the `NullsOrdering` overloads of `OrderBy`, `OrderByDescending`,
    /// `OrderByDistance` and `OrderByDistanceDescending` (RavenDB 7.2): where the ordering
    /// just added puts the documents that have no value for it.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # use ravendb_client::documents::session::{NullsOrdering, OrderingType};
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// // order by Age as long desc nulls last
    /// let oldest_first = session
    ///     .query::<serde_json::Value>()
    ///     .order_by_descending_with("Age", OrderingType::Long)
    ///     .nulls(NullsOrdering::Last)
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// The query fails if the last ordering isn't by a field or by a spatial distance (C# has
    /// no such overload for score, random or custom-sorter orderings).
    pub fn nulls(self, nulls: NullsOrdering) -> Self {
        self.with(|q| q.nulls(nulls))
    }

    /// Port of `OrderByScore`.
    pub fn order_by_score(self) -> Self {
        self.with(|q| q.order_by_score(false))
    }

    /// Port of `OrderByScoreDescending`.
    pub fn order_by_score_descending(self) -> Self {
        self.with(|q| q.order_by_score(true))
    }

    /// Port of `RandomOrdering()` (turns caching off).
    pub fn random_ordering(self) -> Self {
        self.with(|q| q.random_ordering(None))
    }

    /// Port of `RandomOrdering(seed)`.
    pub fn random_ordering_with_seed(self, seed: impl AsRef<str>) -> Self {
        self.with(|q| q.random_ordering(Some(seed.as_ref())))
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

    /// Port of `Distinct`: `select distinct`.
    pub fn distinct(self) -> Self {
        self.with(AbstractDocumentQuery::distinct)
    }

    // ---- includes and outputs --------------------------------------------------------

    /// Port of `Include(path)`: loads the documents `path` refers to with the results, into
    /// the session.
    pub fn include(self, path: impl Into<FieldPath>) -> Self {
        let path = path.into();
        self.with(|q| q.include(path.as_str()))
    }

    /// Port of `Include(Action<IQueryIncludeBuilder>)`: brings counters, time series,
    /// compare exchange values, revisions and documents along with the results, in the same
    /// request. They land in the session, so reading them afterwards costs no request.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// use ravendb_client::documents::session::IncludeBuilder;
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let users = session
    ///     .query_collection::<serde_json::Value>("Users")
    ///     .with_includes(
    ///         IncludeBuilder::new()
    ///             .include_counter("likes")
    ///             .include_time_series("HeartRate")
    ///             .include_compare_exchange_value("Email"),
    ///     )
    ///     .as_projection::<serde_json::Value>()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn with_includes(self, includes: crate::documents::session::IncludeBuilder) -> Self {
        use super::abstract_document_query::QueryIncludes;
        self.with(|q| q.include_builder(QueryIncludes::from_builder(includes)?))
    }

    /// Port of `Statistics(out QueryStatistics)`: `stats` is filled in when the query runs.
    pub fn statistics(mut self, stats: &'s mut QueryStatistics) -> Self {
        self.inner.statistics(stats);
        self
    }

    /// Port of `Timings(out QueryTimings)`: `timings` is filled in when the query runs.
    pub fn timings(mut self, timings: &'s mut QueryTimings) -> Self {
        self.inner.include_timings(timings);
        self
    }

    /// Port of `IncludeExplanations(out Explanations)`: `explanations` is filled in when the
    /// query runs.
    pub fn include_explanations(self, explanations: &'s mut Explanations) -> Self {
        self.with(|q| q.include_explanations(None, explanations))
    }

    /// Port of `IncludeExplanations(options, out Explanations)`.
    pub fn include_explanations_with(
        self,
        options: &ExplanationOptions,
        explanations: &'s mut Explanations,
    ) -> Self {
        self.with(|q| q.include_explanations(Some(options), explanations))
    }

    /// Port of `Highlight(fieldName, fragmentLength, fragmentCount, out Highlightings)`:
    /// `highlightings` gets the highlighted fragments of `field` when the query runs.
    pub fn highlight(
        self,
        field: impl Into<FieldPath>,
        fragment_length: i32,
        fragment_count: i32,
        highlightings: &'s mut Highlightings,
    ) -> Self {
        let field = field.into();
        self.with(|q| {
            q.highlight(
                field.as_str(),
                fragment_length,
                fragment_count,
                None,
                highlightings,
            )
        })
    }

    /// Port of `Highlight(fieldName, fragmentLength, fragmentCount, options, out Highlightings)`.
    pub fn highlight_with(
        self,
        field: impl Into<FieldPath>,
        fragment_length: i32,
        fragment_count: i32,
        options: &HighlightingOptions,
        highlightings: &'s mut Highlightings,
    ) -> Self {
        let field = field.into();
        self.with(|q| {
            q.highlight(
                field.as_str(),
                fragment_length,
                fragment_count,
                Some(options),
                highlightings,
            )
        })
    }

    // ---- customization ---------------------------------------------------------------

    /// Port of `NoTracking`: the results aren't tracked by the session.
    pub fn no_tracking(mut self) -> Self {
        self.inner.no_tracking();
        self
    }

    /// Port of `NoCaching`: the query bypasses the HTTP cache.
    pub fn no_caching(mut self) -> Self {
        self.inner.no_caching();
        self
    }

    /// Port of `WithTag` (RavenDB 7.2): a label of your choosing that the server gets with
    /// the query (in the `tag` query-string parameter), for telling queries apart in its logs
    /// and traffic watch. A later call replaces the tag; a blank tag fails the query.
    pub fn with_tag(mut self, tag: impl AsRef<str>) -> Self {
        self.inner.apply(|q| q.with_tag(tag.as_ref()));
        self
    }

    /// Port of `WaitForNonStaleResults(waitTimeout)`: waits until the index is up to date
    /// (up to `timeout`, or the conventions' `wait_for_non_stale_results_timeout`).
    pub fn wait_for_non_stale_results(mut self, timeout: Option<Duration>) -> Self {
        self.inner.wait_for_non_stale_results(timeout);
        self
    }

    /// Port of `Customize(x => x.Projection(behavior))`.
    pub fn projection(mut self, behavior: ProjectionBehavior) -> Self {
        self.inner.projection(behavior);
        self
    }

    /// Port of `BeforeQueryExecuted`: `action` can change the [`IndexQuery`] before it is
    /// sent.
    pub fn before_query_executed(
        mut self,
        action: impl FnMut(&mut IndexQuery) + Send + 's,
    ) -> Self {
        self.inner.before_query_executed.push(Box::new(action));
        self
    }

    /// Port of `AfterQueryExecuted`: `action` sees the [`QueryResult`] after the query ran.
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

    /// Port of `Customize`: applies several customizations at once.
    pub fn customize(
        mut self,
        customize: impl FnOnce(&mut DocumentQueryCustomization<'_, 's>),
    ) -> Self {
        customize(&mut DocumentQueryCustomization::new(&mut self.inner));
        self
    }

    /// Port of `AddParameter`: a named parameter for the query (`$name`).
    pub fn add_parameter(self, name: impl AsRef<str>, value: impl Serialize) -> Self {
        self.with_value(&value, |q, v| q.add_parameter(name.as_ref(), v))
    }

    /// Port of `ShardContext(builder)`: on a sharded database, runs the query only on the
    /// shards that hold the given documents or prefixes.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let orders = session
    ///     .query_collection::<serde_json::Value>("Orders")
    ///     .shard_context(|b| {
    ///         b.by_document_id("companies/1");
    ///     })
    ///     .where_equals("Company", "companies/1")
    ///     .as_projection::<serde_json::Value>()
    ///     .await?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn shard_context(
        self,
        builder: impl FnOnce(
            &mut crate::documents::session::querying::sharding::QueryShardedContextBuilder,
        ),
    ) -> Self {
        let mut context =
            crate::documents::session::querying::sharding::QueryShardedContextBuilder::default();
        builder(&mut context);
        self.with(|q| q.shard_context(&context))
    }

    // ---- group by and filter -----------------------------------------------------------

    /// Port of `GroupBy(fieldName, params fieldNames)`: a dynamic map-reduce query.
    pub fn group_by<I, F>(mut self, fields: I) -> GroupByDocumentQuery<'s, T, M>
    where
        I: IntoIterator<Item = F>,
        F: Into<GroupBy>,
    {
        let fields = fields
            .into_iter()
            .map(|f| {
                let group_by = f.into();
                (group_by.field, group_by.method)
            })
            .collect();
        self.inner.apply(|q| q.group_by(fields));
        GroupByDocumentQuery::new(self)
    }

    /// Port of `Filter(builder, limit)`: conditions applied to the results after the index
    /// query (`filter …`), optionally scanning at most `limit` results.
    pub fn filter(self, builder: impl FnOnce(&mut FilterFactory<'_, 's>)) -> Self {
        self.filter_internal(i32::MAX, builder)
    }

    /// Port of `Filter(builder, limit)` with a limit (`filter_limit`).
    pub fn filter_with_limit(
        self,
        limit: i32,
        builder: impl FnOnce(&mut FilterFactory<'_, 's>),
    ) -> Self {
        self.filter_internal(limit, builder)
    }

    fn filter_internal(
        mut self,
        limit: i32,
        builder: impl FnOnce(&mut FilterFactory<'_, 's>),
    ) -> Self {
        self.inner.push_filter_mode(true);
        builder(&mut FilterFactory {
            query: &mut self.inner,
        });
        self.inner.apply(|q| q.add_filter_limit(limit));
        self.inner.pop_filter_mode();
        self
    }

    // ---- projections -----------------------------------------------------------------

    /// Port of `SelectFields<TProjection>(params string[] fields)`: projects the given
    /// fields (each named as itself) into untracked `P` values.
    pub fn select_fields<P: DeserializeOwned>(
        self,
        fields: impl IntoIterator<Item = impl Into<FieldPath>>,
    ) -> DocumentQuery<'s, P, Projected> {
        let fields: Vec<String> = fields.into_iter().map(|f| f.into().into_string()).collect();
        let mut data = QueryData::new(fields.clone(), fields);
        data.is_project_into = true;
        self.select_fields_with(data)
    }

    /// Port of `SelectFields<TProjection>(QueryData)`: a projection with field names,
    /// result names, functions and loaded documents.
    ///
    /// A field named like the identity property of `T` (`Id`) selects the document id
    /// (`id()`) when `P` has a field of that name too, as C# does for a projection type with
    /// an identity property.
    pub fn select_fields_with<P: DeserializeOwned>(
        mut self,
        mut query_data: QueryData,
    ) -> DocumentQuery<'s, P, Projected> {
        query_data.is_project_into = true;
        let identity = self.inner.identity_property.filter(|id| {
            super::field_names::field_names_of::<P>().is_some_and(|names| names.contains(id))
        });
        self.inner
            .apply(|q| q.apply_projection(query_data, identity));
        self.retype()
    }

    /// Port of `SelectFields<TProjection>()`: projects the fields of `P` (its serialized
    /// field names, read from its `Deserialize` implementation).
    pub fn project_into<P: DeserializeOwned>(mut self) -> DocumentQuery<'s, P, Projected> {
        if self.inner.is_projected() {
            self.inner.fail(Error::invalid_operation(
                "Projection is already done. You should not project your result twice.",
            ));
            return self.retype();
        }
        match super::field_names::field_names_of::<P>() {
            Some(fields) => {
                let mut data = QueryData::new(fields.iter().copied(), fields.iter().copied());
                data.is_project_into = true;
                self.select_fields_with(data)
            }
            None => {
                self.inner.fail(Error::invalid_argument(format!(
                    "{} has no fields to project: project_into needs a struct with named fields",
                    std::any::type_name::<P>()
                )));
                self.retype()
            }
        }
    }

    /// Port of `SelectTimeSeries(b => b.Raw<TTimeSeries>(queryText))`: projects the result of
    /// a time-series query (`from Heartrate between $start and $end group by '1 hour' select
    /// max()`) for each document, read as
    /// [`TimeSeriesRawResult`](crate::documents::queries::time_series::TimeSeriesRawResult),
    /// [`TimeSeriesAggregationResult`](crate::documents::queries::time_series::TimeSeriesAggregationResult)
    /// or a type of your own.
    pub fn select_time_series<R: DeserializeOwned>(
        self,
        time_series_query: impl AsRef<str>,
    ) -> DocumentQuery<'s, R, Projected> {
        use crate::constants::time_series::{QUERY_FUNCTION, SELECT_FIELD_NAME};
        let field = format!("{SELECT_FIELD_NAME}({})", time_series_query.as_ref());
        self.select_fields_with(QueryData::new([field], [QUERY_FUNCTION]))
    }

    /// Returns the results as untracked `P` values without changing the query: for
    /// map-reduce and group-by results, raw projections and other results that aren't
    /// entities (C#'s `Query<TResult>` over such results).
    pub fn as_projection<P>(self) -> DocumentQuery<'s, P, Projected> {
        self.retype()
    }

    /// Port of `OfType<TResult>()`: the same query, with results of type `R`.
    pub fn of_type<R>(self) -> DocumentQuery<'s, R, M> {
        self.retype()
    }

    /// Port of `GetIndexQuery`: the query as it would be sent (before the
    /// `before_query_executed` callbacks).
    pub fn index_query(&self) -> Result<IndexQuery> {
        self.inner.index_query()
    }

    /// Port of `IsDistinct`.
    pub fn is_distinct(&self) -> bool {
        self.inner.is_distinct()
    }

    /// Port of `IndexName`: the queried index, `None` for a collection query.
    pub fn index_name(&self) -> Option<&str> {
        self.inner.index_name.as_deref()
    }

    /// Port of `CollectionName`: the queried collection, `None` for an index query.
    pub fn collection_name(&self) -> Option<&str> {
        self.inner.collection_name.as_deref()
    }

    /// Port of `GetQueryResultAsync`: runs the query and returns the server's raw result.
    pub async fn query_result(self) -> Result<QueryResult> {
        Ok(self.inner.execute(None).await?.query_result())
    }

    /// Port of `CountAsync`: the number of matching documents (`Take(0)`). Fails if it
    /// doesn't fit an `i32`; use [`long_count`](Self::long_count).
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

    /// Port of `CountLazilyAsync`: the number of matching documents, counted when the
    /// [`Lazy`] is first asked for its value, in one request with the session's other lazy
    /// operations. The value fails if the count doesn't fit an `i32`; use
    /// [`long_count_lazily`](Self::long_count_lazily).
    ///
    /// As with [`lazily`](DocumentQuery::lazily), a query with out parameters
    /// ([`statistics`](Self::statistics), …) or `after_query_executed` callbacks fails.
    pub fn count_lazily(self) -> Lazy<i32> {
        self.inner.count_lazily()
    }

    /// Port of `LongCountLazilyAsync`.
    pub fn long_count_lazily(self) -> Lazy<i64> {
        self.inner.long_count_lazily()
    }

    /// Port of `MoreLikeThis`, `Spatial`, `SuggestUsing` and friends: gives access to the
    /// untyped core, for the query features in other modules.
    pub(crate) fn inner_mut(&mut self) -> &mut AbstractDocumentQuery<'s> {
        &mut self.inner
    }
}

impl<'s, T, M: QueryResultMode<T>> DocumentQuery<'s, T, M> {
    async fn execute(self, take: Option<i64>) -> Result<Vec<M::Item>> {
        let executed: ExecutedQuery<'s> = self.inner.execute(take).await?;
        executed.complete::<T, M>()
    }

    /// Port of `ToListAsync`: runs the query. Awaiting the query does the same.
    pub async fn to_list(self) -> Result<Vec<M::Item>> {
        self.execute(None).await
    }

    /// Port of `FirstAsync`: the first result; fails if there is none.
    pub async fn first(self) -> Result<M::Item> {
        self.execute(Some(1))
            .await?
            .into_iter()
            .next()
            .ok_or_else(|| Error::invalid_operation("Sequence contains no elements"))
    }

    /// Port of `FirstOrDefaultAsync`: the first result, or `None`.
    pub async fn first_or_none(self) -> Result<Option<M::Item>> {
        Ok(self.execute(Some(1)).await?.into_iter().next())
    }

    /// Port of `SingleAsync`: the only result; fails if there are none or several.
    pub async fn single(self) -> Result<M::Item> {
        let mut results = self.execute(Some(2)).await?.into_iter();
        match (results.next(), results.next()) {
            (Some(item), None) => Ok(item),
            (None, _) => Err(Error::invalid_operation("Sequence contains no elements")),
            (Some(_), Some(_)) => Err(Error::invalid_operation(
                "Sequence contains more than one element",
            )),
        }
    }

    /// Port of `SingleOrDefaultAsync`: the only result or `None`; fails if there are
    /// several.
    pub async fn single_or_none(self) -> Result<Option<M::Item>> {
        let mut results = self.execute(Some(2)).await?.into_iter();
        match (results.next(), results.next()) {
            (item, None) => Ok(item),
            (Some(_), Some(_)) => Err(Error::invalid_operation(
                "Sequence contains more than one element",
            )),
            (None, Some(_)) => Ok(None),
        }
    }

    /// Port of `LazilyAsync()`: the results, fetched when the [`Lazy`] is first asked for
    /// its value ([`Lazy::value`]), in one request with the session's other lazy operations
    /// (lazy loads, other lazy queries).
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # #[derive(Debug, serde::Serialize, serde::Deserialize, Document)]
    /// # struct User { id: Option<String>, name: String, age: i32 }
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let adults = session.query::<User>().where_greater_than("age", 17).lazily();
    /// let count = session.query::<User>().count_lazily();
    /// // One request runs both queries:
    /// let adults = adults.value(session).await?;
    /// let count = count.value(session).await?;
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// C# fills the out parameters ([`statistics`](Self::statistics),
    /// [`timings`](Self::timings), [`include_explanations`](Self::include_explanations),
    /// [`highlight`](Self::highlight)) and runs the `after_query_executed` callbacks when the
    /// lazy value is evaluated. They borrow from the query, which the [`Lazy`] outlives, so
    /// here a lazy query that has any of them fails with
    /// [`Error::InvalidOperation`](crate::Error::InvalidOperation): run the query now to get
    /// them. `before_query_executed` callbacks run when the query is queued.
    pub fn lazily(self) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
    {
        self.inner.lazily::<T, M>(None)
    }

    /// Port of `LazilyAsync(onEval)`: as [`lazily`](Self::lazily), running `on_eval` with the
    /// results once they arrive.
    pub fn lazily_with<F>(self, on_eval: F) -> Lazy<Vec<M::Item>>
    where
        T: 'static,
        F: FnOnce(&[M::Item]) + Send + 'static,
    {
        self.inner
            .lazily::<T, M>(Some(Box::new(move |items: &Vec<M::Item>| on_eval(items))))
    }

    /// Port of `AnyAsync`: whether anything matches.
    pub async fn any(mut self) -> Result<bool> {
        if self.inner.is_distinct() {
            // for distinct it is cheaper to do count 1
            return Ok(!self.execute(Some(1)).await?.is_empty());
        }
        self.inner.take(0);
        Ok(self.inner.execute(None).await?.total_results() > 0)
    }
}

/// Streaming.
impl<'s, T: Document> DocumentQuery<'s, T, Tracked> {
    /// Port of `Advanced.StreamAsync(query)` (and its `out StreamQueryStatistics`): streams
    /// the results, read while the response arrives. The entities aren't tracked; the
    /// [`StreamResults`] don't borrow the session and have the query's
    /// [`statistics`](StreamResults::statistics). Counts as a session request.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # #[derive(Debug, serde::Serialize, serde::Deserialize, Document)]
    /// # struct User { id: Option<String>, name: String, age: i32 }
    /// use futures_util::TryStreamExt;
    ///
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let mut users = session.query::<User>().where_greater_than("age", 17).stream().await?;
    /// while let Some(user) = users.try_next().await? {
    ///     println!("{:?}: {}", user.id, user.document.name);
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// C# takes the query (`session.Advanced.StreamAsync(query)`); a query here borrows the
    /// session, so it streams itself. Streams fill no out parameters
    /// ([`statistics`](Self::statistics), …) and run no `after_query_executed` callbacks, as
    /// in C#. Queries that wait for non-stale results can't be streamed
    /// ([`Error::NotSupported`]).
    pub async fn stream(self) -> Result<StreamResults<T>> {
        stream_entities(self.inner.into_stream_parts()?).await
    }
}

impl<'s, P: DeserializeOwned + Send + 'static> DocumentQuery<'s, P, Projected> {
    /// Port of `Advanced.StreamAsync(query)` for a projection
    /// ([`select_fields`](DocumentQuery::select_fields),
    /// [`select_time_series`](DocumentQuery::select_time_series), …): see the
    /// [entity version](DocumentQuery::stream). A time-series query streams
    /// [`TimeSeriesRawResult`](crate::documents::queries::time_series::TimeSeriesRawResult)s
    /// or [`TimeSeriesAggregationResult`](crate::documents::queries::time_series::TimeSeriesAggregationResult)s
    /// with all their entries;
    /// [`stream_time_series`](DocumentQuery::stream_time_series) reads the entries one by
    /// one (C#'s `TimeSeriesStreamResult`).
    pub async fn stream(self) -> Result<StreamResults<P>> {
        stream_projections(self.inner.into_stream_parts()?).await
    }
}

impl<'s, R: TimeSeriesQueryStreamResult> DocumentQuery<'s, R, Projected> {
    /// Port of `Advanced.StreamAsync(query)` for a time-series query (C#'s
    /// `IAsyncTimeSeriesSessionStreamOperations<T>`, and its `out StreamQueryStatistics`):
    /// streams the results of a query that selects a time series
    /// ([`select_time_series`](DocumentQuery::select_time_series)), a
    /// [`TimeSeriesStreamResult`](crate::documents::commands::TimeSeriesStreamResult) per
    /// document, whose entries are read from the response one by one.
    ///
    /// The result type the query selected says what the entries are:
    /// [`TimeSeriesRawResult`](crate::documents::queries::time_series::TimeSeriesRawResult)
    /// streams [`TimeSeriesEntry`](crate::documents::operations::time_series::TimeSeriesEntry)s,
    /// [`TimeSeriesAggregationResult`](crate::documents::queries::time_series::TimeSeriesAggregationResult)
    /// streams [`TimeSeriesRangeAggregation`](crate::documents::queries::time_series::TimeSeriesRangeAggregation)s,
    /// and their typed forms stream typed entries.
    ///
    /// ```no_run
    /// # use ravendb_client::prelude::*;
    /// # #[derive(Debug, serde::Serialize, serde::Deserialize, Document)]
    /// # struct User { id: Option<String>, name: String, age: i32 }
    /// use futures_util::TryStreamExt;
    /// use ravendb_client::documents::queries::time_series::TimeSeriesRawResult;
    ///
    /// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
    /// let mut results = session
    ///     .query::<User>()
    ///     .where_greater_than("age", 17)
    ///     .select_time_series::<TimeSeriesRawResult>("from HeartRates")
    ///     .stream_time_series()
    ///     .await?;
    /// while let Some(mut result) = results.try_next().await? {
    ///     while let Some(entry) = result.entries.try_next().await? {
    ///         println!("{:?} {}: {:?}", result.id, entry.timestamp, entry.values);
    ///     }
    /// }
    /// # Ok(())
    /// # }
    /// ```
    ///
    /// [`stream`](Self::stream) reads each result whole instead (C#'s `Result.Results`).
    /// Counts as a session request; see the [entity version](DocumentQuery::stream) for
    /// what streams don't do.
    pub async fn stream_time_series(self) -> Result<TimeSeriesStreamResults<R>> {
        stream_time_series(self.inner.into_stream_parts()?).await
    }
}

impl<'s, T, M> DocumentQuery<'s, T, M> {
    /// Port of `Advanced.StreamIntoAsync(query, output)`: writes the raw stream response
    /// (the JSON object with the statistics and `Results`) to `output` as it arrives.
    /// Counts as a session request.
    ///
    /// As in C#, it doesn't raise the session's
    /// [`on_before_query`](super::AdvancedSessionOperations::on_before_query) event
    /// (`stream` does).
    pub async fn stream_into<W>(self, output: &mut W) -> Result<()>
    where
        W: AsyncWrite + Unpin + Send + ?Sized,
    {
        stream_query_into(self.inner.into_stream_into_parts()?, output).await
    }
}

impl<'s, T: 's, M: QueryResultMode<T>> IntoFuture for DocumentQuery<'s, T, M> {
    type Output = Result<Vec<M::Item>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(self.to_list())
    }
}

/// Port of `IFilterFactory<T>` (`FilterFactory<T>`): the conditions of a
/// [`filter`](DocumentQuery::filter) clause.
pub struct FilterFactory<'q, 's> {
    query: &'q mut AbstractDocumentQuery<'s>,
}

impl fmt::Debug for FilterFactory<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("FilterFactory").finish_non_exhaustive()
    }
}

impl FilterFactory<'_, '_> {
    fn value(
        &mut self,
        value: &impl Serialize,
        operation: impl FnOnce(&mut AbstractDocumentQuery<'_>, ParameterValue) -> Result<()>,
    ) -> &mut Self {
        let value = to_parameter(value);
        self.query.apply(|q| operation(q, value?));
        self
    }

    /// Port of `Equals(fieldName, value)`.
    pub fn equals(&mut self, field: impl Into<FieldPath>, value: impl Serialize) -> &mut Self {
        let field = field.into().into_string();
        self.value(&value, |q, v| {
            q.where_equals(WhereParams::with_value(field, WhereValue::Value(v)))
        })
    }

    /// Port of `Equals(fieldName, MethodCall)`.
    pub fn equals_method(
        &mut self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> &mut Self {
        let params = WhereParams::method(field.into().into_string(), method);
        self.query.apply(|q| q.where_equals(params));
        self
    }

    /// Port of `Equals(WhereParams)`.
    pub fn equals_params(&mut self, params: WhereParams) -> &mut Self {
        self.query.apply(|q| q.where_equals(params));
        self
    }

    /// Port of `NotEquals(fieldName, value)`.
    pub fn not_equals(&mut self, field: impl Into<FieldPath>, value: impl Serialize) -> &mut Self {
        let field = field.into().into_string();
        self.value(&value, |q, v| {
            q.where_not_equals(WhereParams::with_value(field, WhereValue::Value(v)))
        })
    }

    /// Port of `NotEquals(WhereParams)`.
    pub fn not_equals_params(&mut self, params: WhereParams) -> &mut Self {
        self.query.apply(|q| q.where_not_equals(params));
        self
    }

    /// Port of `GreaterThan`.
    pub fn greater_than(
        &mut self,
        field: impl Into<FieldPath>,
        value: impl Serialize,
    ) -> &mut Self {
        let field = field.into();
        self.value(&value, |q, v| {
            q.where_compare(WhereOperator::GreaterThan, field.as_str(), v, false)
        })
    }

    /// Port of `GreaterThanOrEqual`.
    pub fn greater_than_or_equal(
        &mut self,
        field: impl Into<FieldPath>,
        value: impl Serialize,
    ) -> &mut Self {
        let field = field.into();
        self.value(&value, |q, v| {
            q.where_compare(WhereOperator::GreaterThanOrEqual, field.as_str(), v, false)
        })
    }

    /// Port of `LessThan`.
    pub fn less_than(&mut self, field: impl Into<FieldPath>, value: impl Serialize) -> &mut Self {
        let field = field.into();
        self.value(&value, |q, v| {
            q.where_compare(WhereOperator::LessThan, field.as_str(), v, false)
        })
    }

    /// Port of `LessThanOrEqual`.
    pub fn less_than_or_equal(
        &mut self,
        field: impl Into<FieldPath>,
        value: impl Serialize,
    ) -> &mut Self {
        let field = field.into();
        self.value(&value, |q, v| {
            q.where_compare(WhereOperator::LessThanOrEqual, field.as_str(), v, false)
        })
    }

    fn compare_method(
        &mut self,
        operator: WhereOperator,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> &mut Self {
        let field = field.into();
        let method = method.into();
        self.query
            .apply(|q| q.where_compare_method(operator, field.as_str(), &method, false));
        self
    }

    /// Port of `GreaterThan(fieldName, MethodCall)` (RavenDB 7.2): `field > now()`, … . The
    /// RQL is C#'s, but a 7.2.11 server rejects `now()` and `today()` in `filter`; use them in
    /// `where`.
    pub fn greater_than_method(
        &mut self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> &mut Self {
        self.compare_method(WhereOperator::GreaterThan, field, method)
    }

    /// Port of `GreaterThanOrEqual(fieldName, MethodCall)` (RavenDB 7.2).
    pub fn greater_than_or_equal_method(
        &mut self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> &mut Self {
        self.compare_method(WhereOperator::GreaterThanOrEqual, field, method)
    }

    /// Port of `LessThan(fieldName, MethodCall)` (RavenDB 7.2).
    pub fn less_than_method(
        &mut self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> &mut Self {
        self.compare_method(WhereOperator::LessThan, field, method)
    }

    /// Port of `LessThanOrEqual(fieldName, MethodCall)` (RavenDB 7.2).
    pub fn less_than_or_equal_method(
        &mut self,
        field: impl Into<FieldPath>,
        method: impl Into<MethodCall>,
    ) -> &mut Self {
        self.compare_method(WhereOperator::LessThanOrEqual, field, method)
    }

    /// Port of `AndAlso`.
    pub fn and_also(&mut self) -> &mut Self {
        self.query.apply(|q| q.and_also(false));
        self
    }

    /// Port of `OrElse`.
    pub fn or_else(&mut self) -> &mut Self {
        self.query.apply(AbstractDocumentQuery::or_else);
        self
    }

    /// Port of `Not`.
    pub fn not(&mut self) -> &mut Self {
        self.query.negate_next();
        self
    }

    /// Port of `OpenSubclause`.
    pub fn open_subclause(&mut self) -> &mut Self {
        self.query.apply(AbstractDocumentQuery::open_subclause);
        self
    }

    /// Port of `CloseSubclause`.
    pub fn close_subclause(&mut self) -> &mut Self {
        self.query.apply(AbstractDocumentQuery::close_subclause);
        self
    }
}
