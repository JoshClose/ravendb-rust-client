//! Port of `Raven.Client/Documents/Session/Operations/QueryOperation.cs`.

use crate::constants::documents::metadata;
use crate::constants::time_series::QUERY_FUNCTION;
use crate::documents::commands::QueryCommand;
use crate::documents::queries::{IndexQuery, QueryResult};
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::query_result_mode::{ConvertContext, QueryResultMode};
use crate::documents::session::tokens::FieldsToFetchToken;
use crate::exceptions::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::Value;
use std::time::{Duration, Instant};

/// Port of `QueryOperation`: sends a query for the session and turns its results into
/// entities.
///
/// The lazy query operation and streaming build on this: [`create_request`](Self::create_request)
/// gives the command (or the [`index_query`](Self::index_query) to send another way),
/// [`set_result`](Self::set_result) checks and keeps the server's result, and
/// [`complete`](Self::complete) converts and tracks the results.
#[derive(Debug)]
pub(crate) struct QueryOperation {
    index_name: Option<String>,
    index_query: IndexQuery,
    fields_to_fetch: Option<FieldsToFetchToken>,
    no_tracking: bool,
    metadata_only: bool,
    index_entries_only: bool,
    is_project_into: bool,
    current_query_results: Option<QueryResult>,
    started: Option<Instant>,
}

impl QueryOperation {
    /// Port of the `QueryOperation` constructor.
    pub(crate) fn new(
        index_name: Option<String>,
        index_query: IndexQuery,
        fields_to_fetch: Option<FieldsToFetchToken>,
        disable_entities_tracking: bool,
        is_project_into: bool,
    ) -> Self {
        Self {
            index_name,
            index_query,
            fields_to_fetch,
            no_tracking: disable_entities_tracking,
            metadata_only: false,
            index_entries_only: false,
            is_project_into,
            current_query_results: None,
            started: None,
        }
    }

    /// Port of `IndexQuery`: what the lazy query operation (`LazyQueryOperation`) sends.
    #[allow(dead_code)] // the extension point for lazy queries
    pub(crate) fn index_query(&self) -> &IndexQuery {
        &self.index_query
    }

    /// Port of `CurrentQueryResults`.
    pub(crate) fn current_query_results(&self) -> Option<&QueryResult> {
        self.current_query_results.as_ref()
    }

    /// Takes the result kept by [`set_result`](Self::set_result).
    pub(crate) fn into_query_result(self) -> Option<QueryResult> {
        self.current_query_results
    }

    /// Port of `CreateRequest` (with `EnterQueryContext`'s timing): counts the request
    /// against the session's limit.
    pub(crate) fn create_request(
        &mut self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<QueryCommand> {
        session.increment_request_count()?;
        self.started = Some(Instant::now());
        Ok(QueryCommand::new(
            self.index_query.clone(),
            session.conventions.global_http_client_timeout(),
        )?
        .metadata_only(self.metadata_only)
        .index_entries_only(self.index_entries_only))
    }

    /// Port of `SetResult` (`EnsureIsAcceptableAndSaveResult`): fails when the index
    /// doesn't exist or when the query asked for non-stale results and got stale ones.
    pub(crate) fn set_result(&mut self, result: Option<QueryResult>) -> Result<()> {
        let Some(result) = result else {
            return Err(Error::IndexDoesNotExist {
                message: format!(
                    "Could not find index {}",
                    self.index_name.as_deref().unwrap_or_default()
                ),
            });
        };
        let elapsed = self.started.map(|started| started.elapsed());
        ensure_is_acceptable(
            &result,
            self.index_query.wait_for_non_stale_results,
            elapsed,
        )?;
        self.current_query_results = Some(result);
        Ok(())
    }

    /// Port of `Complete<T>`: converts the results, tracking documents in the session (as
    /// the mode says), and registers the included documents.
    pub(crate) fn complete<T, M: QueryResultMode<T>>(
        &self,
        session: &mut AdvancedSessionOperations,
    ) -> Result<Vec<M::Item>> {
        let Some(result) = &self.current_query_results else {
            return Ok(Vec::new());
        };
        if !self.no_tracking {
            session.register_includes(&result.includes);
        }
        let mut items = Vec::with_capacity(result.results.len());
        for document in &result.results {
            let mut context = ConvertContext {
                session,
                fields_to_fetch: self.fields_to_fetch.as_ref(),
                no_tracking: self.no_tracking,
                is_project_into: self.is_project_into,
            };
            items.push(M::convert(&mut context, document.clone())?);
        }
        if !self.no_tracking {
            session.register_missing_includes(
                &result.results,
                &result.includes,
                result.included_paths.as_deref().unwrap_or_default(),
            );
            if result.counter_includes.is_some() {
                let names = result.included_counter_names.clone().unwrap_or_default();
                session.register_counters_by_source(result.counter_includes.as_ref(), &names)?;
            }
            if result.time_series_includes.is_some() {
                session.register_time_series(result.time_series_includes.as_ref())?;
            }
            if result.compare_exchange_value_includes.is_some() {
                session.register_compare_exchange_includes(
                    result.compare_exchange_value_includes.as_ref(),
                    false,
                )?;
            }
            if result.revision_includes.is_some() {
                session.register_revision_includes(result.revision_includes.as_ref())?;
            }
        }
        Ok(items)
    }
}

/// Port of `EnsureIsAcceptable`.
pub(crate) fn ensure_is_acceptable(
    result: &QueryResult,
    wait_for_non_stale_results: bool,
    duration: Option<Duration>,
) -> Result<()> {
    if wait_for_non_stale_results && result.is_stale {
        let elapsed = duration
            .map(|d| format!(" {} ms", group_thousands(d.as_millis())))
            .unwrap_or_default();
        return Err(Error::Timeout {
            message: format!("Waited{elapsed} for the query to return non stale result."),
        });
    }
    Ok(())
}

/// .NET's `#,#;;0` format: thousands separated by commas, `0` for zero.
fn group_thousands(value: u128) -> String {
    let digits = value.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// The metadata of a query result, failing as C#'s `GetMetadata` does when there is none
/// (with C#'s hint for raw facet queries).
pub(crate) fn result_metadata(document: &Value) -> Result<&serde_json::Map<String, Value>> {
    match document.get(metadata::KEY) {
        Some(Value::Object(metadata)) => Ok(metadata),
        _ => {
            let is_facet_result = document.as_object().is_some_and(|object| {
                object.len() == 3
                    && ["Name", "Values", "RemainingTerms"]
                        .iter()
                        .all(|key| object.contains_key(*key))
            });
            if is_facet_result {
                return Err(Error::invalid_operation(
                    "Raw query with aggregation by facet should be called by ExecuteAggregation or ExecuteAggregationAsync method.",
                ));
            }
            Err(Error::invalid_operation("Document must have a metadata"))
        }
    }
}

/// Whether a query result is a projection (`@metadata.@projection` is true).
pub(crate) fn is_projection(metadata: &serde_json::Map<String, Value>) -> bool {
    metadata
        .get(metadata::PROJECTION)
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

/// Port of the projection part of `QueryOperation.Deserialize<T>`: deserializes a projected
/// result into `T`.
///
/// For a single projected field, C# returns the field's value when `T` is a string, a value
/// type or an enum, and the whole projection otherwise. Rust can't ask what `T` is, so the
/// whole projection is tried first and the field's value second.
pub(crate) fn deserialize_projection<T: DeserializeOwned>(
    context: &ConvertContext<'_, '_>,
    id: Option<&str>,
    document: Value,
) -> Result<T> {
    let describe = || {
        format!(
            "query result '{}' as {}",
            id.unwrap_or_default(),
            std::any::type_name::<T>()
        )
    };
    let single = context
        .fields_to_fetch
        .filter(|f| f.projections.as_ref().is_some_and(|p| p.len() == 1));
    let Some(fields_to_fetch) = single else {
        return T::deserialize(&document).map_err(|e| Error::deserialization(&describe(), e));
    };
    let projection = fields_to_fetch
        .projections
        .as_ref()
        .and_then(|p| p[0].clone())
        .unwrap_or_default();
    let mut projection_field = projection.as_str();
    if let Some(alias) = &fields_to_fetch.source_alias {
        if let Some(rest) = projection_field.strip_prefix(alias.as_str()) {
            // remove source-alias from projection name
            projection_field = rest.get(1..).unwrap_or_default();
        }
        if projection_field.contains('\'') && projection_field.len() >= 2 {
            // projection field is quoted, remove quotes
            projection_field = &projection_field[1..projection_field.len() - 1];
        }
    }
    let field_value = document.get(projection_field).cloned();
    let is_time_series_field = projection.starts_with(QUERY_FUNCTION);
    let mut candidate = document;
    if !context.is_project_into || is_time_series_field {
        let first_field = fields_to_fetch.fields_to_fetch.first().cloned().flatten();
        if is_time_series_field || first_field.as_deref() == Some(projection.as_str()) {
            match &field_value {
                Some(inner @ Value::Object(_)) => candidate = inner.clone(),
                Some(inner @ Value::Array(_)) => candidate = inner.clone(),
                None | Some(Value::Null) => candidate = Value::Null,
                Some(_) => {}
            }
        }
    }
    match T::deserialize(&candidate) {
        Ok(value) => Ok(value),
        Err(error) => match field_value {
            Some(value) => {
                T::deserialize(&value).map_err(|_| Error::deserialization(&describe(), error))
            }
            None => Err(Error::deserialization(&describe(), error)),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn stale_results_fail_when_waiting() {
        let result = QueryResult {
            is_stale: true,
            ..QueryResult::default()
        };
        assert!(ensure_is_acceptable(&result, false, None).is_ok());
        let error =
            ensure_is_acceptable(&result, true, Some(Duration::from_millis(15_250))).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Waited 15,250 ms for the query to return non stale result."
        );
        assert_eq!(group_thousands(0), "0");
        assert_eq!(group_thousands(999), "999");
        assert_eq!(group_thousands(1_000_000), "1,000,000");
    }

    #[test]
    fn facet_results_in_raw_queries_get_a_hint() {
        let error = result_metadata(&json!({ "Name": "a", "Values": [], "RemainingTerms": [] }))
            .unwrap_err();
        assert!(error.to_string().contains("ExecuteAggregation"));
        assert!(result_metadata(&json!({ "Name": "a" })).is_err());
    }
}
