//! Running a document query: port of `InitializeQueryOperation`, `InitAsync` and
//! `ExecuteActualQueryAsync`.
//!
//! `InitializeQueryOperation` is where C# raises the session's `OnBeforeQuery` event, so
//! the event is raised for the queries that go through it: executed queries (`InitAsync`),
//! lazy queries and lazy counts (`GetLazyQueryOperation`, `CountLazilyAsync`), and streams
//! (`PerformQueryStreamOperation` in `AsyncDocumentSession.Stream.cs`). `StreamIntoAsync`
//! and aggregation and suggestion queries call `GetIndexQuery` alone and raise nothing.

use super::{AbstractDocumentQuery, AfterStreamCallback};
use crate::documents::queries::{IndexQuery, QueryResult};
use crate::documents::session::operations::query_operation::QueryOperation;
use crate::documents::session::query_result_mode::QueryResultMode;
use crate::documents::session::tokens::FieldsToFetchToken;
use crate::documents::session::{
    AdvancedSessionOperations, BeforeQueryEvent, DocumentQueryCustomization,
};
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
    /// Port of `OnBeforeQueryInvoke` with a `BeforeQueryEventArgs` of this query: runs the
    /// session's `before_query` handlers, which may change the query through its
    /// customization.
    pub(crate) fn invoke_before_query(&mut self) {
        let handlers = self.session.events.before_query.snapshot();
        if handlers.is_empty() {
            return;
        }
        let mut event = BeforeQueryEvent::new(DocumentQueryCustomization::new(self));
        for handler in handlers {
            handler(&mut event);
        }
    }

    /// The query as a stream sends it, and what converting its results needs, with the
    /// `AfterStreamExecuted` callbacks: the start of C#'s `PerformQueryStreamOperation`,
    /// which calls `InitializeQueryOperation` (raising `OnBeforeQuery`) before
    /// `GetIndexQuery` (with the `BeforeQueryExecuted` callbacks). C# fills no out
    /// parameters and runs no `AfterQueryExecuted` callbacks for streams.
    pub(crate) fn into_stream_parts(mut self) -> Result<QueryStreamParts<'s>> {
        if let Some(error) = self.take_error() {
            return Err(error);
        }
        self.invoke_before_query();
        self.into_stream_into_parts()
    }

    /// The query as `stream_into` sends it. C#'s `StreamIntoAsync` calls `GetIndexQuery`
    /// (with the `BeforeQueryExecuted` callbacks) without `InitializeQueryOperation`, so
    /// `OnBeforeQuery` isn't raised.
    pub(crate) fn into_stream_into_parts(mut self) -> Result<QueryStreamParts<'s>> {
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

    /// Port of `InitializeQueryOperation`: raises `OnBeforeQuery`, then builds the index
    /// query (running the `BeforeQueryExecuted` callbacks) and the operation.
    pub(crate) fn initialize_query_operation(&mut self) -> Result<QueryOperation> {
        self.invoke_before_query();
        self.build_query_operation()
    }

    /// The rest of `InitializeQueryOperation`, after `OnBeforeQuery`: `GetIndexQuery` (with
    /// the `BeforeQueryExecuted` callbacks) and the operation. Fails with the error a
    /// handler's customization recorded, if any.
    pub(crate) fn build_query_operation(&mut self) -> Result<QueryOperation> {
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

impl AdvancedSessionOperations {
    /// Raises `OnBeforeQuery` for a query streamed as an [`IndexQuery`] (`stream_query` and
    /// `stream_raw_query`: C#'s `StreamAsync(query)`, which goes through
    /// `InitializeQueryOperation`). There is no query builder to customize, so the handlers
    /// customize a raw query with the same RQL, and what they changed is applied to
    /// `index_query`: waiting for non-stale results, caching, the projection behavior, the
    /// query tag (RavenDB 7.2) and their `BeforeQueryExecuted` callbacks. Returns the `AfterStreamExecuted` callbacks
    /// they added, for the stream to run.
    pub(crate) fn invoke_before_query_for_stream(
        &mut self,
        index_query: &mut IndexQuery,
    ) -> Result<Vec<AfterStreamCallback>> {
        if self.events.before_query.is_empty() {
            return Ok(Vec::new());
        }
        let mut query = AbstractDocumentQuery::new(self, None, None, false, None);
        query.apply(|q| q.raw_query(index_query.query.clone()));
        query.invoke_before_query();
        if let Some(error) = query.take_error() {
            return Err(error);
        }
        if query.wait_for_non_stale_results {
            index_query.wait_for_non_stale_results = true;
            index_query.wait_for_non_stale_results_timeout = query.timeout;
        }
        if query.disable_caching {
            index_query.disable_caching = true;
        }
        if let Some(behavior) = query.projection_behavior {
            index_query.projection_behavior = Some(behavior);
        }
        // 7.2: `WithTag` from a handler, which C#'s `GetIndexQuery` writes to `IndexQuery.Tag`.
        if let Some(tag) = query.query_tag() {
            index_query.tag = Some(tag.to_owned());
        }
        for callback in &mut query.before_query_executed {
            callback(index_query);
        }
        Ok(std::mem::take(&mut query.after_stream_executed))
    }
}

#[cfg(test)]
mod tests {
    use crate::documents::queries::QueryOperator;
    use crate::documents::session::DocumentSession;
    use crate::{DocumentStore, Error};
    use serde::{Deserialize, Serialize};
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::time::Duration;

    #[derive(Debug, Serialize, Deserialize, crate::Document)]
    struct User {
        #[serde(default)]
        id: Option<String>,
        name: String,
    }

    // Nothing here sends a request: the store points at a closed port.
    fn offline_store() -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store")
    }

    /// A session whose `before_query` handler counts its calls.
    fn counting_session(store: &DocumentStore) -> (DocumentSession, Arc<AtomicUsize>) {
        let mut session = store.open_session().expect("session");
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&calls);
        let _kept = session.advanced().on_before_query(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        (session, calls)
    }

    #[test]
    fn before_query_handlers_change_the_query_that_is_built() {
        let store = offline_store();
        let _store_level = store.on_before_query(|event| {
            assert_eq!(event.session().database_name(), "db");
            assert_eq!(event.session().number_of_requests(), 0);
            event
                .query_customization()
                .wait_for_non_stale_results(Some(Duration::from_secs(7)));
        });
        let mut session = store.open_session().expect("session");
        let session_level = session.advanced().on_before_query(|event| {
            assert!(format!("{event:?}").contains("BeforeQueryEvent"));
            event
                .query_customization()
                .no_caching()
                .before_query_executed(|index_query| index_query.skip_duplicate_checking = true);
        });

        let mut query = session.query::<User>().where_equals("name", "a");
        // GetIndexQuery alone raises nothing.
        let untouched = query.index_query().expect("index query");
        assert!(!untouched.wait_for_non_stale_results && !untouched.disable_caching);
        // InitializeQueryOperation raises the store's handler, then the session's, and the
        // query's own BeforeQueryExecuted callbacks run on the customized query.
        let operation = query.inner.initialize_query_operation().expect("operation");
        let index_query = operation.index_query();
        assert_eq!(index_query.query, "from 'Users' where name = $p0");
        assert!(index_query.wait_for_non_stale_results);
        assert_eq!(
            index_query.wait_for_non_stale_results_timeout,
            Some(Duration::from_secs(7))
        );
        assert!(index_query.disable_caching);
        assert!(index_query.skip_duplicate_checking);
        drop(query);

        // Unregistered from the session, the store's copy still runs; a handler added to
        // the store later reaches only sessions opened afterwards.
        session_level.unregister();
        let _later = store.on_before_query(|event| {
            event.query_customization().no_caching();
        });
        let mut query = session.query::<User>();
        let operation = query.inner.initialize_query_operation().expect("operation");
        assert!(operation.index_query().wait_for_non_stale_results);
        assert!(!operation.index_query().disable_caching);
        drop(query);
        let mut session = store.open_session().expect("session");
        let mut query = session.query::<User>();
        let operation = query.inner.initialize_query_operation().expect("operation");
        assert!(operation.index_query().disable_caching);
    }

    #[test]
    fn before_query_is_raised_where_csharp_initializes_the_query_operation() {
        let store = offline_store();
        let (mut session, calls) = counting_session(&store);

        // Lazy queries and lazy counts: when queued.
        let _results = session.query::<User>().lazily();
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let _count = session.query::<User>().count_lazily();
        let _long_count = session.raw_query::<User>("from Users").long_count_lazily();
        assert_eq!(calls.load(Ordering::SeqCst), 3);

        // Streams (PerformQueryStreamOperation), but not StreamIntoAsync.
        let parts = session.query::<User>().inner.into_stream_parts();
        assert!(parts.is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 4);
        let parts = session.query::<User>().inner.into_stream_into_parts();
        assert!(parts.is_ok());
        assert_eq!(calls.load(Ordering::SeqCst), 4);

        // Aggregation and suggestion queries call GetIndexQuery alone.
        let _facets = session
            .query::<User>()
            .aggregate_by(|facet| facet.by_field("name"))
            .execute_lazy();
        let _suggestions = session
            .query::<User>()
            .suggest_using(|suggestion| suggestion.by_field("name", "a"))
            .execute_lazy();
        assert_eq!(calls.load(Ordering::SeqCst), 4);

        // A query that failed while it was built raises nothing.
        let failed = session
            .query::<User>()
            .where_equals("name", "a")
            .using_default_operator(QueryOperator::Or)
            .lazily();
        assert!(failed.is_value_created(), "failed without being queued");
        assert_eq!(calls.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn index_query_streams_take_the_handlers_customization() {
        use crate::documents::queries::{IndexQuery, ProjectionBehavior};

        let store = offline_store();
        let mut session = store.open_session().expect("session");
        // Without handlers the query is sent as given.
        let mut index_query = IndexQuery::new("from Users");
        let callbacks = session
            .advanced
            .invoke_before_query_for_stream(&mut index_query)
            .expect("no handlers");
        assert!(callbacks.is_empty() && !index_query.disable_caching);

        let registration = session.advanced().on_before_query(|event| {
            event
                .query_customization()
                .no_caching()
                .projection(ProjectionBehavior::FromDocument)
                .before_query_executed(|index_query| index_query.query.push_str(" limit 1"))
                .after_stream_executed(|_| {});
        });
        let callbacks = session
            .advanced
            .invoke_before_query_for_stream(&mut index_query)
            .expect("customized");
        assert_eq!(callbacks.len(), 1);
        assert_eq!(index_query.query, "from Users limit 1");
        assert!(index_query.disable_caching);
        assert_eq!(
            index_query.projection_behavior,
            Some(ProjectionBehavior::FromDocument)
        );
        assert!(!index_query.wait_for_non_stale_results);
        registration.unregister();

        let _wait = session.advanced().on_before_query(|event| {
            event
                .query_customization()
                .wait_for_non_stale_results(Some(Duration::from_secs(3)));
        });
        let mut index_query = IndexQuery::new("from Users");
        session
            .advanced
            .invoke_before_query_for_stream(&mut index_query)
            .expect("customized");
        assert!(index_query.wait_for_non_stale_results);
        assert_eq!(
            index_query.wait_for_non_stale_results_timeout,
            Some(Duration::from_secs(3))
        );

        // The handlers customize a raw query, which can't be reordered.
        let _fail = session.advanced().on_before_query(|event| {
            event.query_customization().random_ordering();
        });
        let error = session
            .advanced
            .invoke_before_query_for_stream(&mut index_query)
            .err()
            .expect("raw query");
        assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
    }

    // 7.2: IDocumentQueryCustomization.WithTag from an OnBeforeQuery handler reaches the
    // query that is sent, for a built query, a lazy one and a stream.
    #[test]
    fn a_handler_tags_the_query() {
        use crate::documents::queries::IndexQuery;

        let store = offline_store();
        let _store_level = store.on_before_query(|event| {
            event.query_customization().with_tag("from-the-store");
        });
        let mut session = store.open_session().expect("session");
        let mut query = session.query::<User>();
        assert_eq!(query.index_query().expect("index query").tag, None);
        let operation = query.inner.initialize_query_operation().expect("operation");
        assert_eq!(
            operation.index_query().tag.as_deref(),
            Some("from-the-store")
        );
        drop(query);
        // The query's own tag is set before the handlers run, so theirs replaces it; a
        // session handler runs after the store's.
        let session_level = session.advanced().on_before_query(|event| {
            event.query_customization().with_tag("from-the-session");
        });
        let mut query = session.query::<User>().with_tag("mine");
        let operation = query.inner.initialize_query_operation().expect("operation");
        assert_eq!(
            operation.index_query().tag.as_deref(),
            Some("from-the-session")
        );
        drop(query);

        // A query streamed as an `IndexQuery` gets the handlers' tag too.
        let mut index_query = IndexQuery::new("from Users");
        session
            .advanced
            .invoke_before_query_for_stream(&mut index_query)
            .expect("customized");
        assert_eq!(index_query.tag.as_deref(), Some("from-the-session"));
        session_level.unregister();

        // A blank tag fails the query, as `with_tag` on the query does.
        let _blank = session.advanced().on_before_query(|event| {
            event.query_customization().with_tag(" ");
        });
        let mut query = session.query::<User>();
        let error = query
            .inner
            .initialize_query_operation()
            .expect_err("a blank tag");
        assert!(
            matches!(&error, Error::InvalidArgument { message }
                if message == "Query tag cannot be null or whitespace. (Parameter 'tag')"),
            "{error}"
        );
        drop(query);
        let error = session
            .advanced
            .invoke_before_query_for_stream(&mut IndexQuery::new("from Users"))
            .err()
            .expect("a blank tag");
        assert!(matches!(error, Error::InvalidArgument { .. }), "{error}");
    }

    #[tokio::test]
    async fn a_handler_error_or_borrowed_callback_fails_the_query() {
        let store = offline_store();
        let mut session = store.open_session().expect("session");
        // RandomOrdering on a raw query throws in C# (AssertNoRawQuery).
        let registration = session.advanced().on_before_query(|event| {
            event.query_customization().random_ordering();
        });
        let error = session
            .raw_query::<User>("from Users")
            .await
            .expect_err("raw queries can't be reordered");
        assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
        assert_eq!(session.advanced().number_of_requests(), 0);
        registration.unregister();

        // A lazy query can't run AfterQueryExecuted callbacks, whoever added them.
        let _after = session.advanced().on_before_query(|event| {
            event.query_customization().after_query_executed(|_| {});
        });
        let lazy = session.query::<User>().lazily();
        let error = lazy.value(&mut session).await.expect_err("refused");
        assert!(
            error.to_string().contains("after_query_executed"),
            "{error}"
        );
        assert_eq!(session.advanced().number_of_requests(), 0);
    }
}
