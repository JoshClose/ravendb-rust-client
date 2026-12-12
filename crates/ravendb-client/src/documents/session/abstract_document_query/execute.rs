//! Running a document query: port of `InitializeQueryOperation`, `InitAsync` and
//! `ExecuteActualQueryAsync`.

use super::{AbstractDocumentQuery, AfterStreamCallback};
use crate::documents::queries::{IndexQuery, QueryResult};
use crate::documents::session::AdvancedSessionOperations;
use crate::documents::session::operations::query_operation::QueryOperation;
use crate::documents::session::query_result_mode::QueryResultMode;
use crate::documents::session::tokens::FieldsToFetchToken;
use crate::exceptions::Result;
use crate::http::RavenCommand;
use std::sync::Arc;

/// A query that ran: the session and the operation holding the server's result, ready to
/// convert the results.
pub(crate) struct ExecutedQuery<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
    pub(crate) operation: QueryOperation,
}

impl ExecutedQuery<'_> {
    /// Port of `QueryOperation.Complete<T>()`.
    pub(crate) fn complete<T, M: QueryResultMode<T>>(self) -> Result<Vec<M::Item>> {
        self.operation.complete::<T, M>(self.session)
    }

    /// Port of `CurrentQueryResults`.
    pub(crate) fn query_result(self) -> QueryResult {
        self.operation.into_query_result().unwrap_or_default()
    }

    /// The total results the server reported.
    pub(crate) fn total_results(&self) -> i64 {
        self.operation
            .current_query_results()
            .map_or(0, |result| result.total_results)
    }
}

/// What streaming a query needs (the start of C#'s `PerformQueryStreamOperation`): the
/// session, the index query and how to convert the results.
pub(crate) struct QueryStreamParts<'s> {
    pub(crate) session: &'s mut AdvancedSessionOperations,
    pub(crate) index_query: IndexQuery,
    pub(crate) index_name: Option<String>,
    pub(crate) fields_to_fetch: Option<FieldsToFetchToken>,
    pub(crate) is_project_into: bool,
    pub(crate) after_stream_executed: Vec<AfterStreamCallback>,
}

impl<'s> AbstractDocumentQuery<'s> {
    /// The query as a stream sends it (`GetIndexQuery`, with the `BeforeQueryExecuted`
    /// callbacks), and what converting its results needs, with the `AfterStreamExecuted`
    /// callbacks. C# fills no out parameters and runs no `AfterQueryExecuted` callbacks for
    /// streams.
    pub(crate) fn into_stream_parts(mut self) -> Result<QueryStreamParts<'s>> {
        if let Some(error) = self.take_error() {
            return Err(error);
        }
        let mut index_query = self.index_query()?;
        for callback in &mut self.before_query_executed {
            callback(&mut index_query);
        }
        Ok(QueryStreamParts {
            session: self.session,
            index_query,
            index_name: self.index_name.take(),
            fields_to_fetch: self.fields_to_fetch_token.take(),
            is_project_into: self.is_project_into,
            after_stream_executed: std::mem::take(&mut self.after_stream_executed),
        })
    }

    /// Port of `ExecuteQueryOperationInternal(take)`: limits the page to `take` (unless a
    /// smaller page was asked for), then runs the query.
    pub(crate) async fn execute(mut self, take: Option<i64>) -> Result<ExecutedQuery<'s>> {
        if let Some(take) = take
            && self.page_size.is_none_or(|page_size| page_size > take)
        {
            self.page_size = Some(take);
        }
        if let Some(error) = self.take_error() {
            return Err(error);
        }
        let operation = self.initialize_query_operation()?;
        self.execute_operation(operation).await
    }

    /// Port of `InitializeQueryOperation`: builds the index query (running the
    /// `BeforeQueryExecuted` callbacks) and the operation.
    pub(crate) fn initialize_query_operation(&mut self) -> Result<QueryOperation> {
        let mut index_query = self.index_query()?;
        for callback in &mut self.before_query_executed {
            callback(&mut index_query);
        }
        Ok(QueryOperation::new(
            self.index_name.clone(),
            index_query,
            self.fields_to_fetch_token.clone(),
            self.disable_entities_tracking,
            self.is_project_into,
        ))
    }

    /// Port of `ExecuteActualQueryAsync`: sends the query, checks the result and runs the
    /// `AfterQueryExecuted` callbacks (statistics, highlightings, explanations and timings
    /// first, as C# registers them first).
    async fn execute_operation(
        mut self,
        mut operation: QueryOperation,
    ) -> Result<ExecutedQuery<'s>> {
        let mut command = operation.create_request(self.session)?;
        let executor = Arc::clone(&self.session.request_executor);
        executor
            .execute(&mut command, Some(&self.session.session_info))
            .await?;
        operation.set_result(command.into_result())?;
        if let Some(result) = operation.current_query_results() {
            self.outputs.update(result);
            for callback in &mut self.after_query_executed {
                callback(result);
            }
        }
        Ok(ExecutedQuery {
            session: self.session,
            operation,
        })
    }
}
