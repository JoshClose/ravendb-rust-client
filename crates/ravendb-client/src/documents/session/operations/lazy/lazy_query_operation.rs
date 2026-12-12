//! Port of `Raven.Client/Documents/Session/Operations/Lazy/LazyQueryOperation.cs`,
//! `LazyAggregationQueryOperation.cs` and `LazySuggestionQueryOperation.cs`.
//!
//! The three C# classes send the same request and differ only in what they make of the
//! [`QueryResult`]: entities (or the total, for lazy counts), facet results or suggestion
//! results. Here one [`LazyQueryOperation`] does the request and the checks and hands the
//! result to a closure that sets the typed value of the [`Lazy`](crate::documents::session::Lazy).

use super::LazyOperation;
use crate::documents::commands::append_tag;
use crate::documents::commands::multi_get::{GetRequest, GetResponse};
use crate::documents::queries::QueryResult;
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::operations::query_operation::QueryOperation;
use crate::exceptions::{Error, Result};
use http::{Method, StatusCode};

/// Turns the checked result of the query into the lazy value (C#'s `Complete<T>()` or
/// `processResults`), and sets it.
pub(crate) type ProcessResult =
    Box<dyn FnOnce(&mut AdvancedSessionOperations, &QueryOperation) -> Result<()> + Send + Sync>;

/// Port of `LazyQueryOperation<T>` (and of the aggregation and suggestion variants).
pub(crate) struct LazyQueryOperation {
    operation: QueryOperation,
    process: Option<ProcessResult>,
    requires_retry: bool,
}

impl LazyQueryOperation {
    pub(crate) fn new(operation: QueryOperation, process: ProcessResult) -> Self {
        Self {
            operation,
            process: Some(process),
            requires_retry: false,
        }
    }
}

impl LazyOperation for LazyQueryOperation {
    fn create_request(
        &mut self,
        _session: &mut AdvancedSessionOperations,
    ) -> Result<Option<GetRequest>> {
        let index_query = self.operation.index_query();
        let content = serde_json::value::to_raw_value(index_query)
            .map_err(|error| Error::serialization("the index query", error))?;
        let mut query = format!("?queryHash={}", index_query.query_hash());
        append_tag(&mut query, index_query);
        Ok(Some(
            GetRequest::new("/queries")
                .method(Method::POST)
                .query(query)
                .can_cache_aggressively(
                    !index_query.disable_caching && !index_query.wait_for_non_stale_results,
                )
                .content(content),
        ))
    }

    fn handle_response(
        &mut self,
        session: &mut AdvancedSessionOperations,
        response: &GetResponse,
    ) -> Result<()> {
        if response.force_retry {
            self.requires_retry = true;
            return Ok(());
        }
        self.requires_retry = false;
        // A query of a missing index answers 404; `set_result` reports it.
        let mut result = match response.status_code {
            StatusCode::NOT_FOUND => None,
            _ => response.result_as::<QueryResult>()?,
        };
        if response.status_code == StatusCode::NOT_MODIFIED
            && let Some(result) = &mut result
        {
            result.duration_in_ms = -1;
        }
        self.operation.set_result(result)?;
        match self.process.take() {
            Some(process) => process(session, &self.operation),
            None => Ok(()),
        }
    }

    fn requires_retry(&self) -> bool {
        self.requires_retry
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocumentStore;
    use crate::documents::queries::IndexQuery;

    // Ported from the Node.js client's WithTagTest.ts "withTag_reachesLazyQueryRequests" (MIT).
    #[test]
    fn sends_the_tag_like_csharp() {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:8080"])
            .database("db")
            .initialize()
            .unwrap();
        let mut session = store.open_session().unwrap();
        let mut index_query = IndexQuery::new("from Orders");
        index_query.tag = Some("lazy query/tag".to_owned());
        let hash = index_query.query_hash();
        let mut operation = LazyQueryOperation::new(
            QueryOperation::new(None, index_query, None, false, false),
            Box::new(|_, _| Ok(())),
        );
        let request = operation
            .create_request(session.advanced())
            .unwrap()
            .unwrap();
        assert_eq!(
            request.query.as_deref(),
            Some(format!("?queryHash={hash}&tag=lazy%20query%2Ftag").as_str())
        );
    }
}
