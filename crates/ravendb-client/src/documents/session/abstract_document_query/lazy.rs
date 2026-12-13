//! Lazy queries: port of `LazilyAsync`, `CountLazilyAsync` and `LongCountLazilyAsync`
//! (`AsyncDocumentQuery.cs`, `GetLazyQueryOperation` in `AbstractDocumentQuery.cs`) and of
//! `ExecuteLazyAsync` of aggregation and suggestion queries.
//!
//! A lazy query is queued in the session and sent, with the session's other lazy
//! operations, in one multi-get request when the first of their values is needed.
//!
//! C# fills the query's `Statistics`, `Timings`, `Explanations` and `Highlightings` out
//! parameters and runs its `AfterQueryExecuted` callbacks when the lazy value is evaluated.
//! Here those borrow from the query builder (`'s`), which a [`Lazy`] outlives, so a lazy
//! query that has any of them fails with [`Error::InvalidOperation`]; run the query now to
//! get them. `before_query_executed` callbacks run when the query is queued, as in C#, and
//! so do the session's `before_query` handlers (`InitializeQueryOperation`); callbacks and
//! out parameters a handler adds are refused like the query's own.

use super::AbstractDocumentQuery;
use super::facets::facet_results;
use super::suggestions::suggestion_results;
use crate::documents::queries::facets::FacetResult;
use crate::documents::queries::suggestions::SuggestionResult;
use crate::documents::session::operations::lazy::{LazyQueryOperation, LazySlot, OnEval};
use crate::documents::session::operations::query_operation::QueryOperation;
use crate::documents::session::query_result_mode::QueryResultMode;
use crate::documents::session::{AdvancedSessionOperations, Lazy};
use crate::exceptions::{Error, Result};
use std::collections::HashMap;
use std::sync::Arc;

/// Why a lazy query refuses out parameters and `after_query_executed` callbacks.
const BORROWED_OUTPUTS: &str = "A lazy query can't fill statistics, timings, explanations or highlightings, or run after_query_executed callbacks: they borrow from the query, and the lazy value outlives it. Run the query now (await it) to get them.";

impl AbstractDocumentQuery<'_> {
    /// The recorded error, or the refusal of what a lazy query can't fill.
    fn check_lazy(&mut self) -> Result<()> {
        if let Some(error) = self.take_error() {
            return Err(error);
        }
        let outputs = &self.outputs;
        if outputs.statistics.is_some()
            || outputs.timings.is_some()
            || outputs.explanations.is_some()
            || !outputs.highlightings.is_empty()
            || !self.after_query_executed.is_empty()
        {
            return Err(Error::invalid_operation(BORROWED_OUTPUTS));
        }
        Ok(())
    }

    /// Port of `InitializeQueryOperation` for a lazy query: raises `OnBeforeQuery`, then
    /// refuses what a lazy query can't fill (whether the query or a handler asked for it)
    /// and builds the operation.
    fn lazy_query_operation(&mut self) -> Result<QueryOperation> {
        if let Some(error) = self.take_error() {
            return Err(error);
        }
        self.invoke_before_query();
        self.check_lazy()?;
        self.build_query_operation()
    }

    /// Queues `operation` with `process`, which turns the query result into the value.
    fn queue<V: Send + 'static>(
        self,
        operation: QueryOperation,
        on_eval: Option<OnEval<V>>,
        process: impl FnOnce(&mut AdvancedSessionOperations, &QueryOperation) -> Result<V>
        + Send
        + Sync
        + 'static,
    ) -> Lazy<V> {
        let slot = LazySlot::new();
        if let Some(on_eval) = on_eval {
            slot.set_on_eval(on_eval);
        }
        let target = Arc::clone(&slot);
        let operation = LazyQueryOperation::new(
            operation,
            Box::new(move |session, operation| {
                target.set(process(session, operation)?);
                Ok(())
            }),
        );
        self.session.add_lazy_operation(Box::new(operation), slot)
    }

    /// Port of `LazilyAsync(onEval)` (`GetLazyQueryOperation`): the results, converted as
    /// the mode says.
    pub(crate) fn lazily<T: 'static, M: QueryResultMode<T>>(
        mut self,
        on_eval: Option<OnEval<Vec<M::Item>>>,
    ) -> Lazy<Vec<M::Item>> {
        let operation = match self.lazy_query_operation() {
            Ok(operation) => operation,
            Err(error) => return Lazy::failed(error),
        };
        self.queue(operation, on_eval, |session, operation| {
            operation.complete::<T, M>(session)
        })
    }

    /// Port of `LongCountLazilyAsync`: the number of matching documents (`Take(0)`).
    pub(crate) fn long_count_lazily(mut self) -> Lazy<i64> {
        self.take(0);
        let operation = match self.lazy_query_operation() {
            Ok(operation) => operation,
            Err(error) => return Lazy::failed(error),
        };
        self.queue(operation, None, |_, operation| Ok(total_results(operation)))
    }

    /// Port of `CountLazilyAsync`: as [`long_count_lazily`](Self::long_count_lazily), failing
    /// when the count doesn't fit an `i32`.
    pub(crate) fn count_lazily(mut self) -> Lazy<i32> {
        self.take(0);
        let operation = match self.lazy_query_operation() {
            Ok(operation) => operation,
            Err(error) => return Lazy::failed(error),
        };
        let slot = LazySlot::new();
        let target = Arc::clone(&slot);
        let operation = LazyQueryOperation::new(
            operation,
            Box::new(move |_, operation| {
                let total = total_results(operation);
                target.set_result(i32::try_from(total).map_err(|_| {
                    Error::invalid_operation(format!(
                        "Number of results is {total} which is greater than Int32.MaxValue. Please use LongCountLazily() method instead of CountLazily()."
                    ))
                }));
                Ok(())
            }),
        );
        self.session.add_lazy_operation(Box::new(operation), slot)
    }

    /// The operation of an aggregation or suggestion query: C# builds its index query
    /// without running the `BeforeQueryExecuted` callbacks.
    fn index_query_operation(&mut self) -> Result<QueryOperation> {
        self.check_lazy()?;
        Ok(QueryOperation::new(
            self.index_name.clone(),
            self.index_query()?,
            None,
            self.disable_entities_tracking,
            false,
        ))
    }

    /// Port of `AggregationQueryBase.ExecuteLazyAsync` (`LazyAggregationQueryOperation`).
    pub(crate) fn execute_aggregation_lazy(
        mut self,
        on_eval: Option<OnEval<HashMap<String, FacetResult>>>,
    ) -> Lazy<HashMap<String, FacetResult>> {
        match self.index_query_operation() {
            Ok(operation) => self.queue(operation, on_eval, |session, operation| {
                match operation.current_query_results() {
                    Some(result) => facet_results(session, result),
                    None => Ok(HashMap::new()),
                }
            }),
            Err(error) => Lazy::failed(error),
        }
    }

    /// Port of `SuggestionQueryBase.ExecuteLazyAsync` (`LazySuggestionQueryOperation`).
    pub(crate) fn execute_suggestions_lazy(
        mut self,
        on_eval: Option<OnEval<HashMap<String, SuggestionResult>>>,
    ) -> Lazy<HashMap<String, SuggestionResult>> {
        match self.index_query_operation() {
            Ok(operation) => self.queue(operation, on_eval, |_, operation| {
                match operation.current_query_results() {
                    Some(result) => suggestion_results(result),
                    None => Ok(HashMap::new()),
                }
            }),
            Err(error) => Lazy::failed(error),
        }
    }
}

/// Port of `QueryResult.TotalResults` of a lazy count.
fn total_results(operation: &QueryOperation) -> i64 {
    operation
        .current_query_results()
        .map_or(0, |result| result.total_results)
}
