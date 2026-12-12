//! Port of `AbstractDocumentQuery.Facets.cs`, and of `AggregationQueryBase` (in
//! `AggregationQuery.cs`): adding facets and running an aggregation query.

use super::{AbstractDocumentQuery, add_parameter_to, token_type_name};
use crate::documents::commands::QueryCommand;
use crate::documents::queries::QueryResult;
use crate::documents::queries::facets::{FacetBase, FacetResult};
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::operations::query_operation::ensure_is_acceptable;
use crate::documents::session::tokens::{FacetToken, QueryToken};
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

/// A query that ran for its facet or suggestion results.
pub(crate) struct ExecutedIndexQuery<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
    pub(crate) result: QueryResult,
    wait_for_non_stale_results: bool,
    duration: Duration,
}

impl ExecutedIndexQuery<'_> {
    /// Port of `QueryOperation.EnsureIsAcceptable`, as `ProcessResults` calls it.
    pub(crate) fn ensure_is_acceptable(&self) -> Result<()> {
        ensure_is_acceptable(
            &self.result,
            self.wait_for_non_stale_results,
            Some(self.duration),
        )
    }

    /// Port of `AggregationQueryBase.ProcessResults` (after the callbacks, which
    /// [`AbstractDocumentQuery::execute_index_query`] runs): the facet results by name, the
    /// included documents registered.
    pub(crate) fn into_facet_results(self) -> Result<HashMap<String, FacetResult>> {
        let results = facet_results(self.session, &self.result)?;
        self.ensure_is_acceptable()?;
        Ok(results)
    }
}

/// The conversion in `AggregationQueryBase.ProcessResults`: the facet results by name, the
/// included documents registered.
pub(crate) fn facet_results(
    session: &mut AdvancedSessionOperations,
    result: &QueryResult,
) -> Result<HashMap<String, FacetResult>> {
    let mut results = HashMap::with_capacity(result.results.len());
    for value in &result.results {
        let facet_result: FacetResult = serde_json::from_value(value.clone())
            .map_err(|error| Error::deserialization("facet/result", error))?;
        results.insert(facet_result.name.clone(), facet_result);
    }
    session.register_includes(&result.includes);
    Ok(results)
}

impl<'s> AbstractDocumentQuery<'s> {
    /// Port of `AggregateBy(FacetBase)`.
    pub(crate) fn aggregate_by(&mut self, facet: &FacetBase) -> Result<()> {
        if let Some(token) = self
            .select_tokens
            .iter()
            .find(|token| !matches!(token, QueryToken::Facet(_)))
        {
            let name = token_type_name(token);
            let short = name.rsplit('.').next().unwrap_or_default();
            return Err(Error::invalid_operation(format!(
                "Aggregation query can select only facets while it got {short} token"
            )));
        }
        let parameters = &mut self.parameters;
        let token = FacetToken::create(facet, &mut |value| add_parameter_to(parameters, value))?;
        self.select_tokens.push(QueryToken::Facet(token));
        Ok(())
    }

    /// Port of `AggregateUsing(facetSetupDocumentId)`.
    pub(crate) fn aggregate_using(&mut self, facet_setup_document_id: &str) -> Result<()> {
        let token = FacetToken::for_setup(facet_setup_document_id)?;
        self.select_tokens.push(QueryToken::Facet(token));
        Ok(())
    }

    /// Port of `AggregationQueryBase.ExecuteAsync` and `SuggestionQueryBase.ExecuteAsync`
    /// up to `ProcessResults`' `InvokeAfterQueryExecuted`: sends the index query (C# skips
    /// the `BeforeQueryExecuted` callbacks here) and runs the `AfterQueryExecuted`
    /// callbacks, statistics included.
    pub(crate) async fn execute_index_query(mut self) -> Result<ExecutedIndexQuery<'s>> {
        if let Some(error) = self.take_error() {
            return Err(error);
        }
        let index_query = self.index_query()?;
        let wait_for_non_stale_results = index_query.wait_for_non_stale_results;
        let session = self.session;
        let mut command = QueryCommand::new(
            index_query,
            session.conventions.global_http_client_timeout(),
        )?;
        let started = Instant::now();
        session.increment_request_count()?;
        let executor = Arc::clone(&session.request_executor);
        executor
            .execute(&mut command, Some(&session.session_info))
            .await?;
        let Some(result) = command.into_result() else {
            return Err(Error::IndexDoesNotExist {
                message: format!(
                    "Could not find index {}",
                    self.index_name.as_deref().unwrap_or_default()
                ),
            });
        };
        let duration = started.elapsed();
        self.outputs.update(&result);
        for callback in &mut self.after_query_executed {
            callback(&result);
        }
        Ok(ExecutedIndexQuery {
            session,
            result,
            wait_for_non_stale_results,
            duration,
        })
    }

    /// Port of `AggregationQueryBase.ExecuteAsync`.
    pub(crate) async fn execute_aggregation(self) -> Result<HashMap<String, FacetResult>> {
        self.execute_index_query().await?.into_facet_results()
    }
}
