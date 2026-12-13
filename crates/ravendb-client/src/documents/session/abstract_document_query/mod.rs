//! Port of `Raven.Client/Documents/Session/AbstractDocumentQuery.cs` and its partial classes
//! (customize, explanations, highlightings, includes, timings): the state of a document
//! query and the operations that add tokens to it.
//!
//! The typed builders ([`DocumentQuery`](super::DocumentQuery),
//! [`RawDocumentQuery`](super::RawDocumentQuery),
//! [`GroupByDocumentQuery`](super::GroupByDocumentQuery)) wrap this untyped core. C#'s
//! `InvalidOperationException`s from builder methods are kept as the first error of the
//! query and returned when it runs (or by `index_query`), so builder methods chain.

mod build;
mod execute;
mod facets;
mod includes;
mod lazy;
mod more_like_this;
mod spatial;
mod suggestions;

pub(crate) use execute::{ExecutedQuery, QueryStreamParts};
pub(crate) use includes::QueryIncludes;

use crate::constants::documents::indexing::fields::DOCUMENT_ID_FIELD_NAME;
use crate::constants::documents::querying::terms::{
    LEFT_NULL_VALUE_OF_BETWEEN_QUERY, RIGHT_NULL_VALUE_OF_BETWEEN_QUERY,
};
use crate::documents::queries::explanation::{ExplanationOptions, Explanations};
use crate::documents::queries::highlighting::{HighlightingOptions, Highlightings};
use crate::documents::queries::parameters::{ParameterValue, to_parameter};
use crate::documents::queries::query_field_util::escape_if_necessary;
use crate::documents::queries::timings::QueryTimings;
use crate::documents::queries::vector::{self, VectorFieldSpec, VectorSearchOptions, VectorValue};
use crate::documents::queries::{
    GroupByMethod, IndexQuery, ProjectionBehavior, QueryData, QueryOperator, QueryResult,
    SearchOperator,
};
use crate::documents::session::method_call::MethodCall;
use crate::documents::session::tokens::{
    CompareExchangeValueIncludesToken, CounterIncludesToken, DeclareToken, FieldsToFetchToken,
    FromToken, GroupByCountToken, GroupByKeyToken, GroupBySumToken, GroupByToken,
    HighlightingToken, LoadToken, MethodsType, MoreLikeThisToken, OrderByToken, QueryToken,
    RevisionIncludesToken, TimeSeriesIncludesToken, WhereOperator, WhereOptions, WhereToken,
    vector_search_token,
};
use crate::documents::session::{
    AdvancedSessionOperations, NullsOrdering, OrderingType, QueryStatistics,
};
use crate::exceptions::{Error, Result};
use indexmap::IndexSet;
use serde::Serialize;
use std::fmt;
use std::time::Duration;

/// A callback run on the [`IndexQuery`] before it is sent (C#'s `BeforeQueryExecuted`).
pub(crate) type BeforeQueryCallback<'s> = Box<dyn FnMut(&mut IndexQuery) + Send + 's>;
/// A callback run on the [`QueryResult`] after the query ran (C#'s `AfterQueryExecuted`).
pub(crate) type AfterQueryCallback<'s> = Box<dyn FnMut(&QueryResult) + Send + 's>;
/// A callback run on each raw result of a stream (C#'s `AfterStreamExecuted`). `'static`,
/// because a stream outlives the query's borrows.
pub(crate) type AfterStreamCallback = Box<dyn FnMut(&serde_json::Value) + Send + 'static>;

/// Port of `WhereParams`: a `where` condition with its options.
///
/// ```
/// use ravendb_client::documents::session::WhereParams;
///
/// let params = WhereParams::new("Address.City", "London")?.nested_path(true).exact(true);
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct WhereParams {
    /// Port of `FieldName`.
    pub field_name: String,
    pub(crate) value: WhereValue,
    /// Port of `AllowWildcards`.
    pub allow_wildcards: bool,
    /// Port of `IsNestedPath`: the field is a path whose parts are escaped one by one.
    pub is_nested_path: bool,
    /// Port of `Exact`: compare case-sensitively.
    pub exact: bool,
}

/// The value of a [`WhereParams`]: a parameter or a server-side method.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum WhereValue {
    Value(ParameterValue),
    Method(MethodCall),
}

impl WhereParams {
    /// A condition on `field_name` with `value`.
    pub fn new(field_name: impl Into<String>, value: impl Serialize) -> Result<Self> {
        Ok(Self::with_value(
            field_name.into(),
            WhereValue::Value(to_parameter(&value)?),
        ))
    }

    /// A condition on `field_name` comparing with a server-side method.
    pub fn method(field_name: impl Into<String>, method: impl Into<MethodCall>) -> Self {
        Self::with_value(field_name.into(), WhereValue::Method(method.into()))
    }

    pub(crate) fn with_value(field_name: String, value: WhereValue) -> Self {
        Self {
            field_name,
            value,
            allow_wildcards: false,
            is_nested_path: false,
            exact: false,
        }
    }

    /// Port of `Exact`.
    #[must_use]
    pub fn exact(mut self, exact: bool) -> Self {
        self.exact = exact;
        self
    }

    /// Port of `IsNestedPath`.
    #[must_use]
    pub fn nested_path(mut self, is_nested_path: bool) -> Self {
        self.is_nested_path = is_nested_path;
        self
    }

    /// Port of `AllowWildcards`.
    #[must_use]
    pub fn allow_wildcards(mut self, allow: bool) -> Self {
        self.allow_wildcards = allow;
        self
    }
}

/// Where the results of a query go besides the returned items: the out-parameters of C#'s
/// `Statistics(out …)`, `Highlight(…, out …)`, `IncludeExplanations(…, out …)` and
/// `Timings(out …)`.
#[derive(Default)]
pub(crate) struct QueryOutputs<'s> {
    pub(crate) statistics: Option<&'s mut QueryStatistics>,
    pub(crate) highlightings: Vec<&'s mut Highlightings>,
    pub(crate) explanations: Option<&'s mut Explanations>,
    pub(crate) timings: Option<&'s mut QueryTimings>,
}

impl QueryOutputs<'_> {
    /// Port of `UpdateStatsHighlightingsAndExplanations`.
    pub(crate) fn update(&mut self, result: &QueryResult) {
        if let Some(stats) = self.statistics.as_deref_mut() {
            stats.update_query_stats(result);
        }
        for highlightings in &mut self.highlightings {
            highlightings.update(result.highlightings.as_ref());
        }
        if let Some(explanations) = self.explanations.as_deref_mut() {
            explanations.update(result.explanations.as_ref());
        }
        if let Some(timings) = self.timings.as_deref_mut() {
            timings.update(result.timings.as_ref());
        }
    }
}

/// Port of `AbstractDocumentQuery<T, TSelf>`: the untyped state of a document query.
pub(crate) struct AbstractDocumentQuery<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
    pub(crate) index_name: Option<String>,
    pub(crate) collection_name: Option<String>,
    /// The serialized name of the root type's identity property (C#'s `RootTypes`).
    pub(crate) identity_property: Option<&'static str>,
    pub(crate) is_group_by: bool,
    pub(crate) is_project_into: bool,
    default_operator: QueryOperator,
    negate: bool,
    current_clause_depth: i32,
    pub(crate) query_raw: Option<String>,
    filter_mode_stack: Vec<bool>,
    pub(crate) parameters: Vec<(String, ParameterValue)>,
    is_intersect: bool,
    pub(crate) page_size: Option<i64>,
    pub(crate) select_tokens: Vec<QueryToken>,
    pub(crate) from_token: FromToken,
    declare_tokens: Option<Vec<DeclareToken>>,
    load_tokens: Option<Vec<LoadToken>>,
    pub(crate) fields_to_fetch_token: Option<FieldsToFetchToken>,
    pub(crate) where_tokens: Vec<QueryToken>,
    group_by_tokens: Vec<GroupByToken>,
    order_by_tokens: Vec<OrderByToken>,
    filter_tokens: Vec<QueryToken>,
    start: i64,
    filter_limit: Option<i64>,
    timeout: Option<Duration>,
    wait_for_non_stale_results: bool,
    statistics_requested: bool,
    pub(crate) disable_entities_tracking: bool,
    disable_caching: bool,
    projection_behavior: Option<ProjectionBehavior>,
    query_tag: Option<String>,
    is_in_more_like_this: bool,
    document_includes: IndexSet<String>,
    pub(crate) counter_includes_tokens: Option<Vec<CounterIncludesToken>>,
    pub(crate) time_series_includes_tokens: Option<Vec<TimeSeriesIncludesToken>>,
    pub(crate) revisions_includes_tokens: Option<Vec<RevisionIncludesToken>>,
    pub(crate) compare_exchange_value_includes_tokens:
        Option<Vec<CompareExchangeValueIncludesToken>>,
    highlighting_tokens: Vec<HighlightingToken>,
    explanation_token: Option<Option<String>>,
    timings_requested: bool,
    pub(crate) outputs: QueryOutputs<'s>,
    pub(crate) before_query_executed: Vec<BeforeQueryCallback<'s>>,
    pub(crate) after_query_executed: Vec<AfterQueryCallback<'s>>,
    pub(crate) after_stream_executed: Vec<AfterStreamCallback>,
    error: Option<Error>,
}

impl fmt::Debug for AbstractDocumentQuery<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentQuery")
            .field("query", &self.to_string())
            .field("parameters", &self.parameters)
            .finish_non_exhaustive()
    }
}

impl<'s> AbstractDocumentQuery<'s> {
    /// Port of the `AbstractDocumentQuery` constructor.
    pub(crate) fn new(
        session: &'s mut AdvancedSessionOperations,
        index_name: Option<String>,
        collection_name: Option<String>,
        is_group_by: bool,
        identity_property: Option<&'static str>,
    ) -> Self {
        let from_token = FromToken::create(index_name.clone(), collection_name.clone(), None);
        Self {
            session,
            index_name,
            collection_name,
            identity_property,
            is_group_by,
            is_project_into: false,
            default_operator: QueryOperator::And,
            negate: false,
            current_clause_depth: 0,
            query_raw: None,
            filter_mode_stack: Vec::new(),
            parameters: Vec::new(),
            is_intersect: false,
            page_size: None,
            select_tokens: Vec::new(),
            from_token,
            declare_tokens: None,
            load_tokens: None,
            fields_to_fetch_token: None,
            where_tokens: Vec::new(),
            group_by_tokens: Vec::new(),
            order_by_tokens: Vec::new(),
            filter_tokens: Vec::new(),
            start: 0,
            filter_limit: None,
            timeout: None,
            wait_for_non_stale_results: false,
            statistics_requested: false,
            disable_entities_tracking: false,
            disable_caching: false,
            projection_behavior: None,
            query_tag: None,
            is_in_more_like_this: false,
            document_includes: IndexSet::new(),
            counter_includes_tokens: None,
            time_series_includes_tokens: None,
            revisions_includes_tokens: None,
            compare_exchange_value_includes_tokens: None,
            highlighting_tokens: Vec::new(),
            explanation_token: None,
            timings_requested: false,
            outputs: QueryOutputs::default(),
            before_query_executed: Vec::new(),
            after_query_executed: Vec::new(),
            after_stream_executed: Vec::new(),
            error: None,
        }
    }

    /// Runs `operation` unless the query already failed, keeping its error.
    pub(crate) fn apply(&mut self, operation: impl FnOnce(&mut Self) -> Result<()>) {
        if self.error.is_some() {
            return;
        }
        if let Err(error) = operation(self) {
            self.error = Some(error);
        }
    }

    /// Records `error` as the query's error, unless it already has one.
    pub(crate) fn fail(&mut self, error: Error) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    pub(crate) fn take_error(&mut self) -> Option<Error> {
        self.error.take()
    }

    /// Port of `IsDistinct`.
    pub(crate) fn is_distinct(&self) -> bool {
        matches!(self.select_tokens.first(), Some(QueryToken::Distinct))
    }

    /// Port of `IsFilterActive`.
    fn is_filter_active(&self) -> bool {
        self.filter_mode_stack.last() == Some(&true)
    }

    /// Port of `SetFilterMode(on)` (entering the scope).
    pub(crate) fn push_filter_mode(&mut self, on: bool) {
        self.filter_mode_stack.push(on);
    }

    /// Port of `SetFilterMode` (disposing the scope).
    pub(crate) fn pop_filter_mode(&mut self) {
        self.filter_mode_stack.pop();
    }

    /// Port of `AddQueryParameter`: `p0`, `p1`, … in the order parameters are added.
    pub(crate) fn add_query_parameter(&mut self, value: ParameterValue) -> String {
        add_parameter_to(&mut self.parameters, value)
    }

    /// Port of `AssertNoRawQuery`.
    fn assert_no_raw_query(&self) -> Result<()> {
        if self.query_raw.is_some() {
            return Err(Error::invalid_operation(
                "RawQuery was called, cannot modify this query by calling on operations that would modify the query (such as Where, Select, OrderBy, GroupBy, etc)",
            ));
        }
        Ok(())
    }

    /// Port of `AssertMethodIsCurrentlySupported`.
    pub(crate) fn assert_method_is_currently_supported(&self, method_name: &str) -> Result<()> {
        if !self.is_filter_active() {
            return Ok(());
        }
        Err(Error::InvalidQuery {
            message: format!(
                "{method_name} is currently unsupported for Filter. If you want to use {method_name} in where method you have to put it before \"Filter\"."
            ),
        })
    }

    /// Port of `GetCurrentWhereTokens`.
    fn current_where_tokens(&mut self) -> Result<&mut Vec<QueryToken>> {
        if self.is_filter_active() {
            return Ok(&mut self.filter_tokens);
        }
        if !self.is_in_more_like_this {
            return Ok(&mut self.where_tokens);
        }
        match self.where_tokens.last_mut() {
            None => Err(Error::invalid_operation(
                "Cannot get 'MoreLikeThisToken' because there are no where tokens specified.",
            )),
            Some(QueryToken::MoreLikeThis(token)) => Ok(&mut token.where_tokens),
            Some(_) => Err(Error::invalid_operation(
                "Last token is not 'MoreLikeThisToken'.",
            )),
        }
    }

    /// Port of `EnsureValidFieldName`.
    pub(crate) fn ensure_valid_field_name(&self, field_name: &str, is_nested_path: bool) -> String {
        if is_nested_path || self.is_group_by {
            return escape_if_necessary(field_name, is_nested_path);
        }
        if self.identity_property == Some(field_name) {
            return DOCUMENT_ID_FIELD_NAME.to_owned();
        }
        escape_if_necessary(field_name, false)
    }

    /// Port of `AppendOperatorIfNeeded`.
    fn append_operator_if_needed(&mut self) -> Result<()> {
        self.assert_no_raw_query()?;
        let default = self.default_operator;
        let tokens = self.current_where_tokens()?;
        append_operator_to(tokens, default);
        Ok(())
    }

    /// Port of `NegateIfNeeded`.
    fn negate_if_needed(&mut self, field_name: Option<&str>) -> Result<()> {
        if !self.negate {
            return Ok(());
        }
        self.negate = false;
        let tokens = self.current_where_tokens()?;
        if tokens.is_empty() || tokens.last().is_some_and(QueryToken::is_open_subclause) {
            match field_name {
                Some(field) => self.where_exists(field)?,
                None => self.where_true()?,
            }
            self.and_also(false)?;
        }
        self.current_where_tokens()?.push(QueryToken::Negate);
        Ok(())
    }

    fn push_where(&mut self, token: WhereToken) -> Result<()> {
        self.current_where_tokens()?.push(QueryToken::Where(token));
        Ok(())
    }

    // ---- customization -------------------------------------------------------------

    /// Port of `UsingDefaultOperator`.
    pub(crate) fn using_default_operator(&mut self, operator: QueryOperator) -> Result<()> {
        if !self.current_where_tokens()?.is_empty() {
            return Err(Error::invalid_operation(
                "Default operator can only be set before any where clause is added.",
            ));
        }
        self.default_operator = operator;
        Ok(())
    }

    /// Port of `WaitForNonStaleResults`.
    pub(crate) fn wait_for_non_stale_results(&mut self, wait_timeout: Option<Duration>) {
        if self.wait_for_non_stale_results {
            let longer = match (self.timeout, wait_timeout) {
                (None, _) => true,
                (Some(current), Some(wait)) => current < wait,
                (Some(_), None) => false,
            };
            if longer {
                self.timeout = wait_timeout;
            }
            return;
        }
        self.wait_for_non_stale_results = true;
        self.timeout = Some(wait_timeout.unwrap_or_else(|| {
            self.session
                .conventions
                .wait_for_non_stale_results_timeout()
        }));
    }

    /// Port of `RandomOrdering()` and `RandomOrdering(seed)`.
    pub(crate) fn random_ordering(&mut self, seed: Option<&str>) -> Result<()> {
        self.assert_no_raw_query()?;
        self.disable_caching = true;
        match seed.filter(|seed| !seed.trim().is_empty()) {
            None => self.order_by_tokens.push(OrderByToken::random()),
            Some(seed) => self.order_by_tokens.push(OrderByToken::create_random(seed)),
        }
        Ok(())
    }

    /// Port of `Projection`.
    pub(crate) fn projection(&mut self, behavior: ProjectionBehavior) {
        self.projection_behavior = Some(behavior);
    }

    /// Port of `WithTag` (RavenDB 7.2): a label of your choosing, sent with the query.
    pub(crate) fn with_tag(&mut self, tag: &str) -> Result<()> {
        if tag.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Query tag cannot be null or whitespace. (Parameter 'tag')",
            ));
        }
        self.query_tag = Some(tag.to_owned());
        Ok(())
    }

    /// The tag set with [`with_tag`](Self::with_tag).
    pub(crate) fn query_tag(&self) -> Option<&str> {
        self.query_tag.as_deref()
    }

    /// Port of `NoTracking`.
    pub(crate) fn no_tracking(&mut self) {
        self.disable_entities_tracking = true;
    }

    /// Port of `NoCaching`.
    pub(crate) fn no_caching(&mut self) {
        self.disable_caching = true;
    }

    /// Port of `Statistics(out stats)`.
    pub(crate) fn statistics(&mut self, stats: &'s mut QueryStatistics) {
        self.statistics_requested = true;
        self.outputs.statistics = Some(stats);
    }

    /// Port of `IncludeTimings(out timings)`.
    pub(crate) fn include_timings(&mut self, timings: &'s mut QueryTimings) {
        self.timings_requested = true;
        self.outputs.timings = Some(timings);
    }

    /// Port of `IncludeExplanations(options, out explanations)`.
    pub(crate) fn include_explanations(
        &mut self,
        options: Option<&ExplanationOptions>,
        explanations: &'s mut Explanations,
    ) -> Result<()> {
        if self.explanation_token.is_some() {
            return Err(Error::invalid_operation(
                "Duplicate 'IncludeExplanations' method calls are forbidden.",
            ));
        }
        let options_parameter = match options {
            Some(options) => Some(self.add_query_parameter(to_parameter(options)?)),
            None => None,
        };
        self.explanation_token = Some(options_parameter);
        self.outputs.explanations = Some(explanations);
        Ok(())
    }

    /// Port of `Highlight(fieldName, fragmentLength, fragmentCount, options, out highlightings)`.
    pub(crate) fn highlight(
        &mut self,
        field_name: &str,
        fragment_length: i32,
        fragment_count: i32,
        options: Option<&HighlightingOptions>,
        highlightings: &'s mut Highlightings,
    ) -> Result<()> {
        highlightings.set_field_name(field_name);
        let options_parameter_name = match options {
            Some(options) => Some(self.add_query_parameter(to_parameter(options)?)),
            None => None,
        };
        self.highlighting_tokens.push(HighlightingToken {
            field_name: field_name.to_owned(),
            fragment_length,
            fragment_count,
            options_parameter_name,
        });
        self.outputs.highlightings.push(highlightings);
        Ok(())
    }

    /// Port of `Include(string path)`.
    pub(crate) fn include(&mut self, path: &str) -> Result<()> {
        self.session.assert_no_includes_in_non_tracking_session()?;
        self.document_includes.insert(path.to_owned());
        Ok(())
    }

    // ---- raw query and parameters ---------------------------------------------------

    /// Port of `RawQuery`.
    pub(crate) fn raw_query(&mut self, query: String) -> Result<()> {
        if !self.select_tokens.is_empty()
            || !self.where_tokens.is_empty()
            || !self.order_by_tokens.is_empty()
            || !self.group_by_tokens.is_empty()
            || !self.filter_tokens.is_empty()
        {
            return Err(Error::invalid_operation(
                "You can only use RawQuery on a new query, without applying any operations (such as Where, Select, OrderBy, GroupBy, etc)",
            ));
        }
        self.query_raw = Some(query);
        Ok(())
    }

    /// Port of `AddParameter`.
    pub(crate) fn add_parameter(&mut self, name: &str, value: ParameterValue) -> Result<()> {
        let name = name.trim_start_matches('$');
        if self.parameters.iter().any(|(existing, _)| existing == name) {
            return Err(Error::invalid_operation(format!(
                "The parameter {name} was already added"
            )));
        }
        self.parameters.push((name.to_owned(), value));
        Ok(())
    }

    /// Port of `ShardContext`: the `__shardContext` parameter, naming the documents or
    /// prefixes whose shards the query runs on.
    pub(crate) fn shard_context(
        &mut self,
        context: &crate::documents::session::querying::sharding::QueryShardedContextBuilder,
    ) -> Result<()> {
        use crate::constants::documents::querying::sharding::SHARD_CONTEXT_PARAMETER_NAME;
        if self
            .parameters
            .iter()
            .any(|(name, _)| name == SHARD_CONTEXT_PARAMETER_NAME)
        {
            // C# adds it to a dictionary, which throws on a second call.
            return Err(Error::invalid_argument(format!(
                "An item with the same key has already been added. Key: {SHARD_CONTEXT_PARAMETER_NAME}"
            )));
        }
        let value = crate::documents::queries::parameters::to_parameter(context)?;
        self.parameters
            .push((SHARD_CONTEXT_PARAMETER_NAME.to_owned(), value));
        Ok(())
    }

    // ---- group by --------------------------------------------------------------------

    /// Port of `GroupBy((string, GroupByMethod), params …)`.
    pub(crate) fn group_by(&mut self, fields: Vec<(String, GroupByMethod)>) -> Result<()> {
        if !self.from_token.is_dynamic() {
            return Err(Error::invalid_operation(
                "GroupBy only works with dynamic queries.",
            ));
        }
        self.assert_no_raw_query()?;
        self.is_group_by = true;
        for (name, method) in fields {
            let field_name = self.ensure_valid_field_name(&name, false);
            self.group_by_tokens
                .push(GroupByToken::create(field_name, method));
        }
        Ok(())
    }

    /// Port of `GroupByKey`.
    pub(crate) fn group_by_key(
        &mut self,
        field_name: Option<String>,
        projected_name: Option<String>,
    ) -> Result<()> {
        self.assert_no_raw_query()?;
        self.is_group_by = true;
        self.select_tokens
            .push(QueryToken::GroupByKey(GroupByKeyToken::create(
                field_name,
                projected_name,
            )));
        Ok(())
    }

    /// Port of `GroupBySum`.
    pub(crate) fn group_by_sum(
        &mut self,
        field_name: &str,
        projected_name: Option<String>,
    ) -> Result<()> {
        self.assert_no_raw_query()?;
        self.is_group_by = true;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.select_tokens
            .push(QueryToken::GroupBySum(GroupBySumToken::create(
                field_name,
                projected_name,
            )));
        Ok(())
    }

    /// Port of `GroupByCount`.
    pub(crate) fn group_by_count(&mut self, projected_name: Option<String>) -> Result<()> {
        self.assert_no_raw_query()?;
        self.is_group_by = true;
        self.select_tokens
            .push(QueryToken::GroupByCount(GroupByCountToken::create(
                projected_name,
            )));
        Ok(())
    }

    // ---- where -----------------------------------------------------------------------

    /// Port of `WhereTrue`.
    pub(crate) fn where_true(&mut self) -> Result<()> {
        self.append_operator_if_needed()?;
        self.negate_if_needed(None)?;
        self.current_where_tokens()?.push(QueryToken::True);
        Ok(())
    }

    /// Port of `MoreLikeThis()` (the start of its scope).
    pub(crate) fn begin_more_like_this(&mut self) -> Result<()> {
        self.assert_no_raw_query()?;
        // C# appends the operator to the where tokens themselves, even in filter mode.
        append_operator_to(&mut self.where_tokens, self.default_operator);
        self.where_tokens
            .push(QueryToken::MoreLikeThis(MoreLikeThisToken::default()));
        self.is_in_more_like_this = true;
        Ok(())
    }

    /// Port of `MoreLikeThisScope.Dispose`.
    pub(crate) fn end_more_like_this(&mut self) {
        self.is_in_more_like_this = false;
    }

    /// The more-like-this token being built.
    pub(crate) fn more_like_this_token(&mut self) -> Option<&mut MoreLikeThisToken> {
        match self.where_tokens.last_mut() {
            Some(QueryToken::MoreLikeThis(token)) => Some(token),
            _ => None,
        }
    }

    /// Port of `Take`.
    pub(crate) fn take(&mut self, count: i64) {
        self.page_size = Some(count);
    }

    /// Port of `Skip`.
    pub(crate) fn skip(&mut self, count: i64) {
        self.start = count;
    }

    /// Port of `WhereLucene`.
    pub(crate) fn where_lucene(
        &mut self,
        field_name: &str,
        where_clause: &str,
        exact: bool,
    ) -> Result<()> {
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let options = exact.then(|| WhereOptions::exact(exact));
        let parameter = self.add_query_parameter(ParameterValue::from(where_clause));
        self.push_where(WhereToken::create(
            WhereOperator::Lucene,
            field_name,
            Some(parameter),
            options,
        ))
    }

    /// Port of `OpenSubclause`.
    pub(crate) fn open_subclause(&mut self) -> Result<()> {
        self.current_clause_depth += 1;
        self.append_operator_if_needed()?;
        self.negate_if_needed(None)?;
        self.current_where_tokens()?
            .push(QueryToken::OpenSubclause {
                boost_parameter_name: None,
            });
        Ok(())
    }

    /// Port of `CloseSubclause`.
    pub(crate) fn close_subclause(&mut self) -> Result<()> {
        self.current_clause_depth -= 1;
        self.current_where_tokens()?
            .push(QueryToken::CloseSubclause {
                boost_parameter_name: None,
            });
        Ok(())
    }

    /// Port of `IfValueIsMethod`.
    fn add_method_token(
        &mut self,
        operator: WhereOperator,
        field_name: String,
        method: &MethodCall,
        exact: bool,
    ) -> Result<()> {
        let (method_type, args, access_path) = match method {
            MethodCall::CmpXchg(cmp_xchg) => {
                let mut args = Vec::with_capacity(cmp_xchg.args.len());
                for arg in &cmp_xchg.args {
                    args.push(self.add_query_parameter(ParameterValue::from_json(arg)));
                }
                (MethodsType::CmpXchg, args, cmp_xchg.access_path.clone())
            }
            MethodCall::Now { offset } => {
                let args = offset
                    .iter()
                    .map(|offset| self.add_query_parameter(ParameterValue::from(offset.as_str())))
                    .collect();
                (MethodsType::Now, args, None)
            }
            MethodCall::Today => (MethodsType::Today, Vec::new(), None),
        };
        self.push_where(WhereToken::create(
            operator,
            field_name,
            None,
            Some(WhereOptions::method(method_type, args, access_path, exact)),
        ))
    }

    /// Port of `VectorSearch` (RavenDB 7.2). As in C#, the token goes to the where tokens
    /// without an operator before it (put `and_also`/`or_else` between a condition and a
    /// vector search), and a pending `not` isn't applied to it.
    pub(crate) fn vector_search(
        &mut self,
        field: VectorFieldSpec,
        value: VectorValue,
        options: VectorSearchOptions,
    ) -> Result<()> {
        if let Some(error) = field.error {
            return Err(Error::invalid_operation(error));
        }
        let value = value.into_spec()?;
        let parameter = self.add_query_parameter(value.parameter);
        let field_expression = vector::field_expression(&field)?;
        let token = vector_search_token(
            field.field_name,
            field_expression,
            parameter,
            options.minimum_similarity,
            options.number_of_candidates,
            options.is_exact,
            value.is_document_id,
            field.task.as_deref(),
            value.task,
        )?;
        self.where_tokens.push(QueryToken::Where(token));
        Ok(())
    }

    /// Port of `WhereGreaterThan`, `WhereGreaterThanOrEqual`, `WhereLessThan` and
    /// `WhereLessThanOrEqual` with a [`MethodCall`] value (`IfValueIsMethod`, RavenDB 7.2).
    pub(crate) fn where_compare_method(
        &mut self,
        operator: WhereOperator,
        field_name: &str,
        method: &MethodCall,
        exact: bool,
    ) -> Result<()> {
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        self.add_method_token(operator, field_name, method, exact)
    }

    /// Port of `WhereEquals(WhereParams)`.
    pub(crate) fn where_equals(&mut self, mut params: WhereParams) -> Result<()> {
        if self.negate {
            self.negate = false;
            return self.where_not_equals(params);
        }
        params.field_name = self.ensure_valid_field_name(&params.field_name, params.is_nested_path);
        self.append_operator_if_needed()?;
        match params.value {
            WhereValue::Method(method) => self.add_method_token(
                WhereOperator::Equals,
                params.field_name,
                &method,
                params.exact,
            ),
            WhereValue::Value(value) => {
                let parameter = self.add_query_parameter(transform_value(value));
                self.push_where(WhereToken::create(
                    WhereOperator::Equals,
                    params.field_name,
                    Some(parameter),
                    Some(WhereOptions::exact(params.exact)),
                ))
            }
        }
    }

    /// Port of `WhereNotEquals(WhereParams)`.
    pub(crate) fn where_not_equals(&mut self, mut params: WhereParams) -> Result<()> {
        if self.negate {
            self.negate = false;
            return self.where_equals(params);
        }
        self.append_operator_if_needed()?;
        params.field_name = self.ensure_valid_field_name(&params.field_name, params.is_nested_path);
        match params.value {
            WhereValue::Method(method) => self.add_method_token(
                WhereOperator::NotEquals,
                params.field_name,
                &method,
                params.exact,
            ),
            WhereValue::Value(value) => {
                let parameter = self.add_query_parameter(transform_value(value));
                self.push_where(WhereToken::create(
                    WhereOperator::NotEquals,
                    params.field_name,
                    Some(parameter),
                    Some(WhereOptions::exact(params.exact)),
                ))
            }
        }
    }

    /// Port of `NegateNext`.
    pub(crate) fn negate_next(&mut self) {
        self.negate = !self.negate;
    }

    /// Port of `WhereIn`.
    pub(crate) fn where_in(
        &mut self,
        field_name: &str,
        values: ParameterValue,
        exact: bool,
    ) -> Result<()> {
        self.assert_method_is_currently_supported("WhereIn")?;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let parameter = self.add_query_parameter(ParameterValue::Seq(transform_enumerable(values)));
        self.push_where(WhereToken::create(
            WhereOperator::In,
            field_name,
            Some(parameter),
            Some(WhereOptions::exact(exact)),
        ))
    }

    /// Port of `WhereStartsWith` and `WhereEndsWith`.
    pub(crate) fn where_starts_or_ends_with(
        &mut self,
        starts_with: bool,
        field_name: &str,
        value: ParameterValue,
        exact: bool,
    ) -> Result<()> {
        self.assert_method_is_currently_supported(if starts_with {
            "WhereStartsWith"
        } else {
            "WhereEndsWith"
        })?;
        let value = transform_value(value);
        self.append_operator_if_needed()?;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.negate_if_needed(Some(&field_name))?;
        let parameter = self.add_query_parameter(value);
        self.push_where(WhereToken::create(
            if starts_with {
                WhereOperator::StartsWith
            } else {
                WhereOperator::EndsWith
            },
            field_name,
            Some(parameter),
            Some(WhereOptions::exact(exact)),
        ))
    }

    /// Port of `WhereBetween`.
    pub(crate) fn where_between(
        &mut self,
        field_name: &str,
        start: ParameterValue,
        end: ParameterValue,
        exact: bool,
    ) -> Result<()> {
        self.assert_method_is_currently_supported("WhereBetween")?;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let from = if start.is_null() {
            ParameterValue::from(LEFT_NULL_VALUE_OF_BETWEEN_QUERY)
        } else {
            transform_value(start)
        };
        let from = self.add_query_parameter(from);
        let to = if end.is_null() {
            ParameterValue::from(RIGHT_NULL_VALUE_OF_BETWEEN_QUERY)
        } else {
            transform_value(end)
        };
        let to = self.add_query_parameter(to);
        self.push_where(WhereToken::create(
            WhereOperator::Between,
            field_name,
            None,
            Some(WhereOptions::between(exact, from, to)),
        ))
    }

    /// Port of `WhereGreaterThan`, `WhereGreaterThanOrEqual`, `WhereLessThan` and
    /// `WhereLessThanOrEqual`.
    pub(crate) fn where_compare(
        &mut self,
        operator: WhereOperator,
        field_name: &str,
        value: ParameterValue,
        exact: bool,
    ) -> Result<()> {
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let value = if value.is_null() {
            ParameterValue::from(match operator {
                WhereOperator::GreaterThan | WhereOperator::GreaterThanOrEqual => "*",
                _ => "NULL",
            })
        } else {
            transform_value(value)
        };
        let parameter = self.add_query_parameter(value);
        self.push_where(WhereToken::create(
            operator,
            field_name,
            Some(parameter),
            Some(WhereOptions::exact(exact)),
        ))
    }

    /// Port of `WhereRegex`.
    pub(crate) fn where_regex(&mut self, field_name: &str, pattern: &str) -> Result<()> {
        self.assert_method_is_currently_supported("WhereRegex")?;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let parameter = self.add_query_parameter(ParameterValue::from(pattern));
        self.push_where(WhereToken::create(
            WhereOperator::Regex,
            field_name,
            Some(parameter),
            None,
        ))
    }

    /// Port of `AndAlso(wrapPreviousQueryClauses)`.
    pub(crate) fn and_also(&mut self, wrap_previous_query_clauses: bool) -> Result<()> {
        let tokens = self.current_where_tokens()?;
        let Some(last) = tokens.last() else {
            return Ok(());
        };
        if matches!(last, QueryToken::Operator(_)) {
            return Err(Error::invalid_operation(
                "Cannot add AND, previous token was already an operator token.",
            ));
        }
        if wrap_previous_query_clauses {
            tokens.insert(
                0,
                QueryToken::OpenSubclause {
                    boost_parameter_name: None,
                },
            );
            tokens.push(QueryToken::CloseSubclause {
                boost_parameter_name: None,
            });
        }
        tokens.push(QueryToken::Operator(QueryOperator::And));
        Ok(())
    }

    /// Port of `OrElse`.
    pub(crate) fn or_else(&mut self) -> Result<()> {
        let tokens = self.current_where_tokens()?;
        let Some(last) = tokens.last() else {
            return Ok(());
        };
        if matches!(last, QueryToken::Operator(_)) {
            return Err(Error::invalid_operation(
                "Cannot add OR, previous token was already an operator token.",
            ));
        }
        tokens.push(QueryToken::Operator(QueryOperator::Or));
        Ok(())
    }

    /// Port of `Boost`.
    pub(crate) fn boost(&mut self, boost: f64) -> Result<()> {
        self.assert_method_is_currently_supported("Boost")?;
        #[allow(clippy::float_cmp, reason = "C# compares the decimal with 1m")]
        let is_default = boost == 1.0;
        if is_default {
            // 1.0 is the default
            return Ok(());
        }
        if boost < 0.0 || boost.is_nan() {
            return Err(Error::invalid_argument(
                "Boost factor must be a non-negative number (Parameter 'boost')",
            ));
        }
        let tokens = self.current_where_tokens()?;
        match tokens.last_mut() {
            Some(QueryToken::Where(token)) => {
                token.options.boost = Some(boost);
                Ok(())
            }
            Some(QueryToken::CloseSubclause { .. }) => {
                let parameter = self.add_query_parameter(ParameterValue::Decimal(boost));
                let tokens = self.current_where_tokens()?;
                let close_index = tokens.len() - 1;
                let mut open_subclause_to_skip = 0;
                for index in (0..close_index).rev() {
                    match &tokens[index] {
                        QueryToken::CloseSubclause { .. } => open_subclause_to_skip += 1,
                        QueryToken::OpenSubclause { .. } if open_subclause_to_skip > 0 => {
                            open_subclause_to_skip -= 1;
                        }
                        QueryToken::OpenSubclause { .. } => {
                            tokens[index] = QueryToken::OpenSubclause {
                                boost_parameter_name: Some(parameter.clone()),
                            };
                            tokens[close_index] = QueryToken::CloseSubclause {
                                boost_parameter_name: Some(parameter),
                            };
                            return Ok(());
                        }
                        _ => {}
                    }
                }
                Ok(())
            }
            other => Err(Error::invalid_operation(format!(
                "Cannot apply boost on: {}",
                other.map_or("null".to_owned(), |t| token_type_name(t))
            ))),
        }
    }

    /// Port of `Fuzzy`.
    pub(crate) fn fuzzy(&mut self, fuzzy: f64) -> Result<()> {
        self.assert_method_is_currently_supported("Fuzzy")?;
        let tokens = self.current_where_tokens()?;
        let Some(QueryToken::Where(token)) = tokens.last_mut() else {
            return Err(Error::invalid_operation(
                "Fuzzy can only be used right after Where clause",
            ));
        };
        if token.where_operator != WhereOperator::Equals {
            return Err(Error::invalid_operation(
                "Fuzzy can only be used right after Where clause with equals operator",
            ));
        }
        if !(0.0..=1.0).contains(&fuzzy) {
            return Err(Error::invalid_argument(
                "Fuzzy distance must be between 0.0 and 1.0 (Parameter 'fuzzy')",
            ));
        }
        token.options.fuzzy = Some(fuzzy);
        Ok(())
    }

    /// Port of `Proximity`.
    pub(crate) fn proximity(&mut self, proximity: i32) -> Result<()> {
        self.assert_method_is_currently_supported("Proximity")?;
        let tokens = self.current_where_tokens()?;
        let token = match tokens.last_mut() {
            Some(QueryToken::Where(token)) if token.where_operator == WhereOperator::Search => {
                token
            }
            _ => {
                return Err(Error::invalid_operation(
                    "Proximity can only be used right after Search clause",
                ));
            }
        };
        if proximity < 0 {
            return Err(Error::invalid_argument(
                "Proximity distance must be a number greater than or equal to 0 (Parameter 'proximity')",
            ));
        }
        token.options.proximity = Some(proximity);
        Ok(())
    }

    /// Port of `OrderBy(field, ordering)` and `OrderByDescending(field, ordering)`.
    pub(crate) fn order_by(
        &mut self,
        field: &str,
        ordering: OrderingType,
        descending: bool,
    ) -> Result<()> {
        self.assert_no_raw_query()?;
        let field = self.ensure_valid_field_name(field, false);
        self.order_by_tokens
            .push(OrderByToken::create(field, ordering, descending));
        Ok(())
    }

    /// Port of `OrderBy(field, sorterName)` and `OrderByDescending(field, sorterName)`.
    pub(crate) fn order_by_sorter(
        &mut self,
        field: &str,
        sorter_name: &str,
        descending: bool,
    ) -> Result<()> {
        if sorter_name.trim().is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null or whitespace. (Parameter 'sorterName')",
            ));
        }
        self.assert_no_raw_query()?;
        let field = self.ensure_valid_field_name(field, false);
        self.order_by_tokens.push(OrderByToken::create_with_sorter(
            field,
            sorter_name.to_owned(),
            descending,
        ));
        Ok(())
    }

    /// Port of `OrderByScore` and `OrderByScoreDescending`.
    pub(crate) fn order_by_score(&mut self, descending: bool) -> Result<()> {
        self.assert_no_raw_query()?;
        self.order_by_tokens.push(if descending {
            OrderByToken::score_descending()
        } else {
            OrderByToken::score_ascending()
        });
        Ok(())
    }

    /// The `NullsOrdering` argument of C#'s `OrderBy`, `OrderByDescending`, `OrderByDistance`
    /// and `OrderByDistanceDescending` overloads (RavenDB 7.2), for the last ordering.
    pub(crate) fn nulls(&mut self, nulls: NullsOrdering) -> Result<()> {
        self.assert_no_raw_query()?;
        if self
            .order_by_tokens
            .last_mut()
            .is_some_and(|token| token.set_nulls(nulls))
        {
            return Ok(());
        }
        Err(Error::invalid_operation(
            "NullsOrdering applies to the last ordering, which must order by a field or by a spatial distance.",
        ))
    }

    /// Adds an `order by` token built elsewhere (spatial distance ordering).
    pub(crate) fn push_order_by(&mut self, token: OrderByToken) -> Result<()> {
        self.assert_no_raw_query()?;
        self.order_by_tokens.push(token);
        Ok(())
    }

    /// Port of `Search`.
    pub(crate) fn search(
        &mut self,
        field_name: &str,
        search_terms: &str,
        operator: SearchOperator,
    ) -> Result<()> {
        self.assert_method_is_currently_supported("Search")?;
        self.append_operator_if_needed()?;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.negate_if_needed(Some(&field_name))?;
        let parameter = self.add_query_parameter(ParameterValue::from(search_terms));
        self.push_where(WhereToken::create(
            WhereOperator::Search,
            field_name,
            Some(parameter),
            Some(WhereOptions::search(operator)),
        ))
    }

    /// Port of `Intersect`.
    pub(crate) fn intersect(&mut self) -> Result<()> {
        let tokens = self.current_where_tokens()?;
        if matches!(
            tokens.last(),
            Some(QueryToken::Where(_) | QueryToken::CloseSubclause { .. })
        ) {
            tokens.push(QueryToken::IntersectMarker);
            self.is_intersect = true;
            Ok(())
        } else {
            Err(Error::invalid_operation(
                "Cannot add INTERSECT at this point.",
            ))
        }
    }

    /// Port of `WhereExists`.
    pub(crate) fn where_exists(&mut self, field_name: &str) -> Result<()> {
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        // RavenDB-14088
        self.negate_if_needed(None)?;
        self.push_where(WhereToken::create(
            WhereOperator::Exists,
            field_name,
            None,
            None,
        ))
    }

    /// Port of `ContainsAny`.
    pub(crate) fn contains_any(&mut self, field_name: &str, values: ParameterValue) -> Result<()> {
        self.assert_method_is_currently_supported("ContainsAny")?;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let parameter = self.add_query_parameter(ParameterValue::Seq(transform_enumerable(values)));
        self.push_where(WhereToken::create(
            WhereOperator::In,
            field_name,
            Some(parameter),
            Some(WhereOptions::exact(false)),
        ))
    }

    /// Port of `ContainsAll`.
    pub(crate) fn contains_all(&mut self, field_name: &str, values: ParameterValue) -> Result<()> {
        self.assert_method_is_currently_supported("ContainsAll")?;
        let field_name = self.ensure_valid_field_name(field_name, false);
        self.append_operator_if_needed()?;
        self.negate_if_needed(Some(&field_name))?;
        let array = transform_enumerable(values);
        if array.is_empty() {
            self.current_where_tokens()?.push(QueryToken::True);
            return Ok(());
        }
        let parameter = self.add_query_parameter(ParameterValue::Seq(array));
        self.push_where(WhereToken::create(
            WhereOperator::AllIn,
            field_name,
            Some(parameter),
            None,
        ))
    }

    /// Port of `Distinct`.
    pub(crate) fn distinct(&mut self) -> Result<()> {
        if self.is_distinct() {
            return Err(Error::invalid_operation(
                "This is already a distinct query.",
            ));
        }
        self.select_tokens.insert(0, QueryToken::Distinct);
        Ok(())
    }

    /// Port of `AddFilterLimit`.
    pub(crate) fn add_filter_limit(&mut self, filter_limit: i32) -> Result<()> {
        if filter_limit <= 0 {
            return Err(Error::InvalidData {
                message: "filter_limit needs to be positive and bigger than 0.".to_owned(),
                source: None,
            });
        }
        if filter_limit != i32::MAX {
            self.filter_limit = Some(i64::from(filter_limit));
        }
        Ok(())
    }

    // ---- projections -----------------------------------------------------------------

    /// Port of `UpdateFieldsToFetchToken`.
    fn update_fields_to_fetch_token(
        &mut self,
        fields_to_fetch: FieldsToFetchToken,
        had_include: bool,
    ) {
        self.fields_to_fetch_token = Some(fields_to_fetch.clone());
        if self.select_tokens.is_empty() {
            self.select_tokens
                .push(QueryToken::FieldsToFetch(fields_to_fetch));
        } else if !had_include {
            match self
                .select_tokens
                .iter_mut()
                .find(|token| matches!(token, QueryToken::FieldsToFetch(_)))
            {
                Some(token) => *token = QueryToken::FieldsToFetch(fields_to_fetch),
                None => self
                    .select_tokens
                    .push(QueryToken::FieldsToFetch(fields_to_fetch)),
            }
        }
    }

    /// Port of the projection part of `CreateDocumentQueryInternal<TResult>(queryData)`:
    /// applies a projection to this query (C# copies the query into a new one of the
    /// result type; the typed builders change their type parameter instead).
    ///
    /// `identity_property` is the identity property of the projection type (C# reads it from
    /// `TProjection`); a field with that name selects `id()`.
    pub(crate) fn apply_projection(
        &mut self,
        query_data: QueryData,
        identity_property: Option<&str>,
    ) -> Result<()> {
        if query_data.fields.is_empty() {
            return Ok(());
        }
        let mut fields: Vec<String> = query_data.fields.clone();
        if !self.is_group_by
            && let Some(id) = identity_property
        {
            for field in &mut fields {
                if field == id {
                    DOCUMENT_ID_FIELD_NAME.clone_into(field);
                }
            }
        }
        let source_alias = source_alias_if_exists(&query_data, &fields);
        let projections = if query_data.projections.is_empty() && query_data.is_custom_function {
            None
        } else {
            Some(query_data.projections.iter().cloned().map(Some).collect())
        };
        let token = FieldsToFetchToken::create(
            fields.into_iter().map(Some).collect(),
            projections,
            query_data.is_custom_function,
            source_alias,
        )?;
        self.update_fields_to_fetch_token(token, query_data.had_any_include);
        self.declare_tokens = query_data.declare_tokens;
        self.load_tokens = query_data.load_tokens;
        self.from_token.alias = query_data.from_alias;
        self.is_project_into = query_data.is_project_into;
        if query_data.projection_behavior.is_some() {
            self.projection_behavior = query_data.projection_behavior;
        }
        Ok(())
    }

    /// Whether a projection was already applied (C#'s `IsProjectInto ||
    /// FieldsToFetchToken.Projections.Length > 0`).
    pub(crate) fn is_projected(&self) -> bool {
        self.is_project_into
            || self
                .fields_to_fetch_token
                .as_ref()
                .and_then(|t| t.projections.as_ref())
                .is_some_and(|p| !p.is_empty())
    }

    /// Port of `GenerateIndexQuery`.
    fn generate_index_query(
        &self,
        query: String,
        parameters: Vec<(String, ParameterValue)>,
    ) -> IndexQuery {
        let mut index_query = IndexQuery::new(query);
        index_query.query_parameters = Some(Vec::new());
        for (name, value) in parameters {
            index_query.set_parameter(name, value);
        }
        index_query.wait_for_non_stale_results = self.wait_for_non_stale_results;
        index_query.wait_for_non_stale_results_timeout = self.timeout;
        index_query.disable_caching = self.disable_caching;
        index_query.projection_behavior = self.projection_behavior;
        index_query.skip_statistics = !self.statistics_requested;
        index_query.tag.clone_from(&self.query_tag);
        index_query
    }

    /// Port of `GetIndexQuery` (without running the `BeforeQueryExecuted` callbacks).
    pub(crate) fn index_query(&self) -> Result<IndexQuery> {
        if let Some(error) = &self.error {
            return Err(clone_error(error));
        }
        let compatibility_mode = self
            .session
            .request_executor
            .last_server_version()
            .is_some_and(|version| version.as_str() < "4.2");
        let mut parameters = self.parameters.clone();
        let query = self.build_query(&mut parameters, compatibility_mode)?;
        Ok(self.generate_index_query(query, parameters))
    }
}

impl fmt::Display for AbstractDocumentQuery<'_> {
    /// Port of `ToString()`: the RQL text, with pagination. A query whose clauses aren't
    /// closed is written as is (C# throws; `index_query` fails).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parameters = self.parameters.clone();
        f.write_str(&self.build_query_text(&mut parameters, false))
    }
}

/// Port of `AddQueryParameter` on a parameter list.
pub(crate) fn add_parameter_to(
    parameters: &mut Vec<(String, ParameterValue)>,
    value: ParameterValue,
) -> String {
    let name = format!("p{}", parameters.len());
    parameters.push((name.clone(), value));
    name
}

/// The operator part of `AppendOperatorIfNeeded`, on a token list.
fn append_operator_to(tokens: &mut Vec<QueryToken>, default: QueryOperator) {
    let Some(last) = tokens.last() else {
        return;
    };
    if matches!(last, QueryToken::True) {
        tokens.push(QueryToken::Operator(default));
        return;
    }
    // `MoreLikeThisToken` is a `WhereToken` in C#, one without options.
    if !matches!(
        last,
        QueryToken::Where(_) | QueryToken::MoreLikeThis(_) | QueryToken::CloseSubclause { .. }
    ) {
        return;
    }
    let last_where = tokens.iter().rev().find_map(|token| match token {
        QueryToken::Where(token) => Some(Some(token)),
        QueryToken::MoreLikeThis(_) => Some(None),
        _ => None,
    });
    let operator = if last_where
        .flatten()
        .is_some_and(|w| w.options.search_operator.is_some())
    {
        // default to OR operator after search if AND was not specified explicitly
        QueryOperator::Or
    } else {
        default
    };
    tokens.push(QueryToken::Operator(operator));
}

/// Port of `TransformValue`.
///
/// C# turns some .NET types into other forms (a `TimeSpan` in a range into ticks, a
/// `DateTimeOffset` with `exact` into a string, `short`/`byte`/`uint`/`ulong` into
/// strings). Rust values reach the query as serde data, so only `char` (a string in .NET's
/// `Convert.ToString`) changes; every integer stays a number.
fn transform_value(value: ParameterValue) -> ParameterValue {
    match value {
        ParameterValue::Char(c) => ParameterValue::String(c.to_string()),
        other => other,
    }
}

/// Port of `TransformEnumerable(UnpackEnumerable(values))`.
fn transform_enumerable(values: ParameterValue) -> Vec<ParameterValue> {
    let mut flat = Vec::new();
    match values {
        ParameterValue::Seq(_) => values.unpack(&mut flat),
        ParameterValue::Null => {}
        other => flat.push(other),
    }
    flat.into_iter().map(transform_value).collect()
}

/// Port of `GetSourceAliasIfExists`.
fn source_alias_if_exists(query_data: &QueryData, fields: &[String]) -> Option<String> {
    if fields.len() != 1 {
        return None;
    }
    let (possible_alias, _) = fields[0].split_once('.')?;
    if query_data.from_alias.as_deref() == Some(possible_alias) {
        return Some(possible_alias.to_owned());
    }
    let load_tokens = query_data.load_tokens.as_ref()?;
    load_tokens
        .iter()
        .any(|token| token.alias == possible_alias)
        .then(|| possible_alias.to_owned())
}

/// A name for a token in error messages (C# writes the token's type name).
fn token_type_name(token: &QueryToken) -> String {
    let name = match token {
        QueryToken::Where(_) => "WhereToken",
        QueryToken::OpenSubclause { .. } => "OpenSubclauseToken",
        QueryToken::CloseSubclause { .. } => "CloseSubclauseToken",
        QueryToken::Operator(_) => "QueryOperatorToken",
        QueryToken::Negate => "NegateToken",
        QueryToken::True => "TrueToken",
        QueryToken::IntersectMarker => "IntersectMarkerToken",
        QueryToken::Distinct => "DistinctToken",
        QueryToken::FieldsToFetch(_) => "FieldsToFetchToken",
        QueryToken::GroupByKey(_) => "GroupByKeyToken",
        QueryToken::GroupBySum(_) => "GroupBySumToken",
        QueryToken::GroupByCount(_) => "GroupByCountToken",
        QueryToken::MoreLikeThis(_) => "MoreLikeThisToken",
        QueryToken::Facet(_) => "FacetToken",
        QueryToken::Suggest(_) => "SuggestToken",
    };
    format!("Raven.Client.Documents.Session.Tokens.{name}")
}

/// A copy of a builder error, for `index_query(&self)`. Errors aren't `Clone` (they may hold
/// sources); builder errors are the message-only kinds.
fn clone_error(error: &Error) -> Error {
    match error {
        Error::InvalidArgument { message } => Error::InvalidArgument {
            message: message.clone(),
        },
        Error::InvalidQuery { message } => Error::InvalidQuery {
            message: message.clone(),
        },
        Error::InvalidData { message, .. } => Error::InvalidData {
            message: message.clone(),
            source: None,
        },
        other => Error::invalid_operation(other.to_string()),
    }
}
