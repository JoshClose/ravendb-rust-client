//! Streaming results through the session: port of `AsyncDocumentSession.Stream.cs`,
//! `IAsyncAdvancedSessionOperations.Stream.cs` (`StreamAsync`, `StreamIntoAsync`) and the
//! stream half of `AsyncDocumentSession.Load.cs` (`LoadIntoStreamAsync`,
//! `LoadStartingWithIntoStreamAsync`), with `InMemoryDocumentSessionOperations.CreateStreamResult`.
//!
//! A stream reads its results while the response arrives, so it can return more results
//! than fit in memory and isn't limited by the session's request budget beyond the one
//! request (query streams count it; document streams don't, as in C#). Streamed entities are
//! never tracked.
//!
//! In C# the query overloads take a LINQ or document query (`Advanced.StreamAsync(query)`).
//! A [`DocumentQuery`](super::DocumentQuery) borrows the session, so here the query builder
//! streams itself: [`DocumentQuery::stream`](super::DocumentQuery::stream),
//! [`RawDocumentQuery::stream`](super::RawDocumentQuery::stream) and their `stream_into`.
//! [`AdvancedSessionOperations::stream_query`] and
//! [`stream_raw_query`](AdvancedSessionOperations::stream_raw_query) take an [`IndexQuery`] or
//! RQL.
//!
//! A time-series query ([`select_time_series`](super::DocumentQuery::select_time_series))
//! streams as the other projections do: each [`StreamResult`] holds a
//! [`TimeSeriesRawResult`](crate::documents::queries::time_series::TimeSeriesRawResult) or
//! [`TimeSeriesAggregationResult`](crate::documents::queries::time_series::TimeSeriesAggregationResult)
//! (port of `AsyncDocumentSession.TimeSeriesStream.cs`). C# streams the entries of each
//! result one by one too (`TimeSeriesStreamEnumerator`); here the entries of one result are
//! read with it.
//!
//! Differences from C#:
//! - Each result is a new value. C# returns the session's instance when the session already
//!   tracks the document; a stream here doesn't borrow the session, so the session can be
//!   used while a stream is read.
//! - The conversion events (`on_before_conversion_to_entity`,
//!   `on_after_conversion_to_entity`) registered when the stream starts run for each result.
//! - The conversion events don't run for the results of projections into types that aren't
//!   entities (`select_fields::<P>`), as for queries.

use super::AdvancedSessionOperations;
use super::abstract_document_query::{AfterStreamCallback, QueryStreamParts};
use super::document::{Document, entity_type_of};
use super::entity_to_json::deserialize_entity;
use super::events::{
    AfterConversionToEntityEvent, AfterConversionToEntityHandler, BeforeConversionToEntityEvent,
    BeforeConversionToEntityHandler,
};
use super::operations::load_operation::LoadOperation;
use super::operations::load_starting_with_operation::LoadStartingWithOperation;
use super::operations::query_operation::deserialize_projection;
use super::operations::stream_operation::{StreamOperation, YieldStreamResults};
use super::stream_query_statistics::StreamQueryStatistics;
use super::tokens::FieldsToFetchToken;
use crate::constants::documents::metadata;
use crate::constants::time_series::QUERY_FUNCTION;
use crate::documents::commands::{GetDocumentsCommand, StreamResult};
use crate::documents::conventions::DocumentConventions;
use crate::documents::queries::IndexQuery;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use bytes::Bytes;
use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;
use futures_util::{Stream, StreamExt};
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::fmt;
use std::future::IntoFuture;
use std::marker::PhantomData;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use tokio::io::AsyncWrite;

/// Streaming.
impl AdvancedSessionOperations {
    /// Port of `StreamAsync<T>(startsWith, matches, start, pageSize, startAfter)`: streams
    /// the documents whose ids start with `prefix` (all documents for an empty prefix), in id
    /// order. Await the builder for a [`StreamResults`].
    ///
    /// Unlike [`load_starting_with`](Self::load_starting_with), the results are read while
    /// they arrive and the entities aren't tracked. It doesn't count as a session request.
    ///
    /// ```no_run
    /// # use ravendb_client::Document;
    /// # use serde::{Deserialize, Serialize};
    /// # #[derive(Serialize, Deserialize, Document)]
    /// # struct User { #[serde(default)] id: Option<String>, name: String }
    /// use futures_util::TryStreamExt;
    ///
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut session = store.open_session()?;
    /// let mut users = session.advanced().stream_starts_with::<User>("users/").await?;
    /// while let Some(user) = users.try_next().await? {
    ///     println!("{:?}: {}", user.id, user.document.name);
    /// }
    /// # Ok(()) }
    /// ```
    pub fn stream_starts_with<T: Document>(
        &mut self,
        prefix: impl Into<String>,
    ) -> StreamStartsWithBuilder<'_, T> {
        StreamStartsWithBuilder {
            session: self,
            prefix: prefix.into(),
            matches: None,
            start: 0,
            page_size: i32::MAX,
            start_after: None,
            _type: PhantomData,
        }
    }

    /// Port of `StreamAsync<T>(IAsyncDocumentQuery<T>)` and
    /// `StreamAsync<T>(query, out StreamQueryStatistics)`: streams the results of a query.
    /// Await the builder for a [`StreamResults`], whose
    /// [`statistics`](StreamResults::statistics) are read before the first result.
    ///
    /// It takes an [`IndexQuery`] and, with [`index_name`](StreamQueryBuilder::index_name),
    /// the index the query reads; a query from the query builder streams itself with
    /// [`DocumentQuery::stream`](super::DocumentQuery::stream). Counts as a session request.
    /// Queries that wait for non-stale results can't be streamed ([`Error::NotSupported`]).
    ///
    /// ```no_run
    /// # use ravendb_client::Document;
    /// # use serde::{Deserialize, Serialize};
    /// # #[derive(Serialize, Deserialize, Document)]
    /// # struct User { #[serde(default)] id: Option<String>, name: String }
    /// use futures_util::TryStreamExt;
    /// use ravendb_client::documents::queries::IndexQuery;
    ///
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut session = store.open_session()?;
    /// let query = IndexQuery::new("from index 'Users/ByName' where Name = $name")
    ///     .with_parameter("name", "John")?;
    /// let users = session
    ///     .advanced()
    ///     .stream_query::<User>(query)
    ///     .index_name("Users/ByName")
    ///     .await?;
    /// println!("{} results", users.statistics().map_or(0, |s| s.total_results));
    /// let users: Vec<_> = users.try_collect().await?;
    /// # Ok(()) }
    /// ```
    pub fn stream_query<T: Document>(&mut self, query: IndexQuery) -> StreamQueryBuilder<'_, T> {
        StreamQueryBuilder {
            session: self,
            query: Ok(query),
            index_name: None,
            _type: PhantomData,
        }
    }

    /// Port of `StreamAsync<T>(IAsyncRawDocumentQuery<T>)`: streams the results of an RQL
    /// query. Add parameters with [`add_parameter`](StreamQueryBuilder::add_parameter).
    ///
    /// ```no_run
    /// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// use futures_util::TryStreamExt;
    ///
    /// let mut session = store.open_session()?;
    /// let names: Vec<_> = session
    ///     .advanced()
    ///     .stream_raw_query::<serde_json::Value>("from Users where Age > $age select Name")
    ///     .add_parameter("age", 30)
    ///     .await?
    ///     .map_ok(|result| result.document)
    ///     .try_collect()
    ///     .await?;
    /// # Ok(()) }
    /// ```
    pub fn stream_raw_query<T: Document>(
        &mut self,
        query: impl Into<String>,
    ) -> StreamQueryBuilder<'_, T> {
        self.stream_query(IndexQuery::new(query))
    }

    /// Port of `StreamIntoAsync(query, output)`: writes the query's raw stream response (the
    /// JSON object with the statistics and `Results`) to `output`, as it arrives. Counts as
    /// a session request.
    pub fn stream_into<'a, W>(
        &'a mut self,
        query: IndexQuery,
        output: &'a mut W,
    ) -> StreamIntoBuilder<'a, W>
    where
        W: AsyncWrite + Unpin + Send + ?Sized,
    {
        StreamIntoBuilder {
            session: self,
            query,
            index_name: None,
            output,
        }
    }

    /// Port of `LoadIntoStreamAsync(ids, output)`: loads documents by id and writes the
    /// server's JSON response (`{"Results":[…],"Includes":{…}}`) to `output` instead of
    /// tracking the entities. Counts as a session request.
    ///
    /// As in C#, nothing is written when the session already has every document (no request
    /// is sent). Nothing is written either when the single requested document doesn't
    /// exist (C# fails with a `NullReferenceException`).
    pub async fn load_into_stream<I, S, W>(&mut self, ids: I, output: &mut W) -> Result<()>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
        W: AsyncWrite + Unpin + Send + ?Sized,
    {
        let ids = ids.into_iter().map(Into::into).collect();
        let operation = LoadOperation::new(self, ids, Vec::new())?;
        let Some(command) = operation.create_request(self)? else {
            return Ok(());
        };
        self.write_documents_response(command, output).await
    }

    /// Port of `LoadStartingWithIntoStreamAsync(idPrefix, output, …)`: loads the documents
    /// whose ids start with `prefix` and writes the server's JSON response to `output`
    /// instead of tracking the entities. Counts as a session request.
    pub fn load_starting_with_into_stream<'a, W>(
        &'a mut self,
        prefix: impl Into<String>,
        output: &'a mut W,
    ) -> LoadStartingWithIntoStreamBuilder<'a, W>
    where
        W: AsyncWrite + Unpin + Send + ?Sized,
    {
        LoadStartingWithIntoStreamBuilder {
            session: self,
            operation: LoadStartingWithOperation::new(prefix.into()),
            output,
        }
    }

    /// Runs a load command and writes its JSON response to `output` (C#'s
    /// `Context.WriteAsync(stream, command.Result.Results.Parent)`).
    async fn write_documents_response<W>(
        &mut self,
        command: GetDocumentsCommand,
        output: &mut W,
    ) -> Result<()>
    where
        W: AsyncWrite + Unpin + Send + ?Sized,
    {
        let mut command = RawResponseCommand {
            inner: command,
            body: None,
        };
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        if let Some(body) = command.body {
            write_all(output, &body).await?;
            flush(output).await?;
        }
        Ok(())
    }

    /// Port of `PerformQueryStreamOperation`.
    async fn perform_query_stream<T: Document>(
        &mut self,
        query: IndexQuery,
        index_name: Option<&str>,
        after_stream_executed: Vec<AfterStreamCallback>,
    ) -> Result<StreamResults<T>> {
        let results = self.start_query_stream(query, index_name).await?;
        let conversion = EntityConversion::new(self).with_after_stream(after_stream_executed);
        Ok(StreamResults::new(results, conversion))
    }

    /// Sends a query stream request and reads up to the first result (the statistics).
    async fn start_query_stream(
        &mut self,
        query: IndexQuery,
        index_name: Option<&str>,
    ) -> Result<YieldStreamResults> {
        let mut operation = StreamOperation::new();
        let mut command = operation.create_query_request(self, query)?;
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        let response = StreamOperation::ensure_is_acceptable(index_name, command.into_result())?;
        operation.set_result(response).await
    }

    /// Port of `StreamIntoAsync(query, output)`.
    async fn query_stream_into<W>(
        &mut self,
        query: IndexQuery,
        index_name: Option<&str>,
        output: &mut W,
    ) -> Result<()>
    where
        W: AsyncWrite + Unpin + Send + ?Sized,
    {
        let mut operation = StreamOperation::new();
        let mut command = operation.create_query_request(self, query)?;
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        let response = StreamOperation::ensure_is_acceptable(index_name, command.into_result())?;
        let mut body = response.into_stream();
        while let Some(chunk) = body.next().await {
            write_all(output, &chunk?).await?;
        }
        flush(output).await
    }
}

/// Port of `PerformQueryStreamOperation` for a query builder whose results are entities.
pub(crate) async fn stream_entities<T: Document>(
    parts: QueryStreamParts<'_>,
) -> Result<StreamResults<T>> {
    let QueryStreamParts {
        session,
        index_query,
        index_name,
        fields_to_fetch,
        is_project_into,
        after_stream_executed,
    } = parts;
    let results = session
        .start_query_stream(index_query, index_name.as_deref())
        .await?;
    let conversion = EntityConversion::new(session)
        .with_projection(fields_to_fetch, is_project_into)
        .with_after_stream(after_stream_executed);
    Ok(StreamResults::new(results, conversion))
}

/// Port of `PerformQueryStreamOperation` for a query builder's projection.
pub(crate) async fn stream_projections<T: DeserializeOwned + Send + 'static>(
    parts: QueryStreamParts<'_>,
) -> Result<StreamResults<T>> {
    let QueryStreamParts {
        session,
        index_query,
        index_name,
        fields_to_fetch,
        is_project_into,
        after_stream_executed,
    } = parts;
    let results = session
        .start_query_stream(index_query, index_name.as_deref())
        .await?;
    let conversion = EntityConversion::new(session)
        .with_projection(fields_to_fetch, is_project_into)
        .with_after_stream(after_stream_executed);
    Ok(StreamResults::new_projected(results, conversion))
}

/// Port of `StreamIntoAsync(query, output)` for a query builder.
pub(crate) async fn stream_query_into<W>(parts: QueryStreamParts<'_>, output: &mut W) -> Result<()>
where
    W: AsyncWrite + Unpin + Send + ?Sized,
{
    let QueryStreamParts {
        session,
        index_query,
        index_name,
        ..
    } = parts;
    session
        .query_stream_into(index_query, index_name.as_deref(), output)
        .await
}

/// A stream of documents by id prefix: [`AdvancedSessionOperations::stream_starts_with`].
/// Await it for a [`StreamResults`].
#[must_use = "a stream does nothing until it is awaited"]
pub struct StreamStartsWithBuilder<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    prefix: String,
    matches: Option<String>,
    start: i32,
    page_size: i32,
    start_after: Option<String>,
    _type: PhantomData<fn() -> T>,
}

impl<T> StreamStartsWithBuilder<'_, T> {
    /// Port of `matches`: only ids whose part after the prefix matches these `|`-separated
    /// patterns (`*` any characters, `?` one character).
    pub fn matches(mut self, matches: impl Into<String>) -> Self {
        self.matches = Some(matches.into());
        self
    }

    /// Port of `start`: how many matching documents to skip (default 0).
    pub fn start(mut self, start: i32) -> Self {
        self.start = start;
        self
    }

    /// Port of `pageSize`: the most documents to return (default: all of them).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }

    /// Port of `startAfter`: only ids after this one (for paging without `start`).
    pub fn start_after(mut self, start_after: impl Into<String>) -> Self {
        self.start_after = Some(start_after.into());
        self
    }
}

impl<T> fmt::Debug for StreamStartsWithBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamStartsWithBuilder")
            .field("prefix", &self.prefix)
            .field("matches", &self.matches)
            .field("start", &self.start)
            .field("page_size", &self.page_size)
            .field("start_after", &self.start_after)
            .finish_non_exhaustive()
    }
}

impl<'s, T: Document> IntoFuture for StreamStartsWithBuilder<'s, T> {
    type Output = Result<StreamResults<T>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let session = self.session;
            let operation = StreamOperation::new();
            let mut command = StreamOperation::create_request(
                Some(&self.prefix),
                self.matches.as_deref(),
                self.start,
                self.page_size,
                None,
                self.start_after.as_deref(),
            );
            let executor = Arc::clone(&session.request_executor);
            executor
                .execute(&mut command, Some(&session.session_info))
                .await?;
            // C# dereferences the missing result; a document stream never gets a 404.
            let response = command.into_result().ok_or_else(Error::invalid_response)?;
            let results = operation.set_result(response).await?;
            Ok(StreamResults::new(results, EntityConversion::new(session)))
        })
    }
}

/// A query stream: [`AdvancedSessionOperations::stream_query`] and
/// [`stream_raw_query`](AdvancedSessionOperations::stream_raw_query). Await it for a
/// [`StreamResults`].
#[must_use = "a stream does nothing until it is awaited"]
pub struct StreamQueryBuilder<'s, T> {
    session: &'s mut AdvancedSessionOperations,
    query: Result<IndexQuery>,
    index_name: Option<String>,
    _type: PhantomData<fn() -> T>,
}

impl<T> StreamQueryBuilder<'_, T> {
    /// The index the query reads (C#'s `query.IndexName`), named in the
    /// [`Error::IndexDoesNotExist`] the stream fails with when the index doesn't exist.
    pub fn index_name(mut self, index_name: impl Into<String>) -> Self {
        self.index_name = Some(index_name.into());
        self
    }

    /// Port of `AddParameter`: sets the query parameter `$name`. A value that doesn't
    /// serialize fails the stream when it is awaited.
    pub fn add_parameter(mut self, name: impl Into<String>, value: impl Serialize) -> Self {
        self.query = self
            .query
            .and_then(|query| query.with_parameter(name, value));
        self
    }
}

impl<T> fmt::Debug for StreamQueryBuilder<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamQueryBuilder")
            .field("query", &self.query)
            .field("index_name", &self.index_name)
            .finish_non_exhaustive()
    }
}

impl<'s, T: Document> IntoFuture for StreamQueryBuilder<'s, T> {
    type Output = Result<StreamResults<T>>;
    type IntoFuture = BoxFuture<'s, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let mut query = self.query?;
            // C#'s StreamAsync(query) raises OnBeforeQuery (InitializeQueryOperation).
            let after_stream = self.session.invoke_before_query_for_stream(&mut query)?;
            self.session
                .perform_query_stream(query, self.index_name.as_deref(), after_stream)
                .await
        })
    }
}

/// A query stream written to an [`AsyncWrite`]: [`AdvancedSessionOperations::stream_into`].
/// Await it to run it.
#[must_use = "a stream does nothing until it is awaited"]
pub struct StreamIntoBuilder<'a, W: ?Sized> {
    session: &'a mut AdvancedSessionOperations,
    query: IndexQuery,
    index_name: Option<String>,
    output: &'a mut W,
}

impl<W: ?Sized> StreamIntoBuilder<'_, W> {
    /// The index the query reads; see [`StreamQueryBuilder::index_name`].
    pub fn index_name(mut self, index_name: impl Into<String>) -> Self {
        self.index_name = Some(index_name.into());
        self
    }
}

impl<W: ?Sized> fmt::Debug for StreamIntoBuilder<'_, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamIntoBuilder")
            .field("query", &self.query)
            .field("index_name", &self.index_name)
            .finish_non_exhaustive()
    }
}

impl<'a, W> IntoFuture for StreamIntoBuilder<'a, W>
where
    W: AsyncWrite + Unpin + Send + ?Sized,
{
    type Output = Result<()>;
    type IntoFuture = BoxFuture<'a, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let StreamIntoBuilder {
                session,
                query,
                index_name,
                output,
            } = self;
            session
                .query_stream_into(query, index_name.as_deref(), output)
                .await
        })
    }
}

/// A load by id prefix written to an [`AsyncWrite`]:
/// [`AdvancedSessionOperations::load_starting_with_into_stream`]. Await it to run it.
#[must_use = "a load does nothing until it is awaited"]
pub struct LoadStartingWithIntoStreamBuilder<'a, W: ?Sized> {
    session: &'a mut AdvancedSessionOperations,
    operation: LoadStartingWithOperation,
    output: &'a mut W,
}

impl<W: ?Sized> LoadStartingWithIntoStreamBuilder<'_, W> {
    /// Port of `matches`: only ids whose part after the prefix matches these `|`-separated
    /// patterns (`*` any characters, `?` one character).
    pub fn matches(mut self, matches: impl Into<String>) -> Self {
        self.operation.matches = Some(matches.into());
        self
    }

    /// Port of `exclude`: leaves out ids matching these `|`-separated patterns.
    pub fn exclude(mut self, exclude: impl Into<String>) -> Self {
        self.operation.exclude = Some(exclude.into());
        self
    }

    /// Port of `start`: how many matching documents to skip (default 0).
    pub fn start(mut self, start: i32) -> Self {
        self.operation.start = start;
        self
    }

    /// Port of `pageSize`: the most documents to return (default 25).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.operation.page_size = page_size;
        self
    }

    /// Port of `startAfter`: only ids after this one (for paging without `start`).
    pub fn start_after(mut self, start_after: impl Into<String>) -> Self {
        self.operation.start_after = Some(start_after.into());
        self
    }
}

impl<W: ?Sized> fmt::Debug for LoadStartingWithIntoStreamBuilder<'_, W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LoadStartingWithIntoStreamBuilder")
            .field("operation", &self.operation)
            .finish_non_exhaustive()
    }
}

impl<'a, W> IntoFuture for LoadStartingWithIntoStreamBuilder<'a, W>
where
    W: AsyncWrite + Unpin + Send + ?Sized,
{
    type Output = Result<()>;
    type IntoFuture = BoxFuture<'a, Self::Output>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let LoadStartingWithIntoStreamBuilder {
                session,
                operation,
                output,
            } = self;
            let command = operation.create_request(session)?;
            session.write_documents_response(command, output).await
        })
    }
}

/// The results of a stream: [`StreamResult`]s read from the response as they arrive, from
/// [`AdvancedSessionOperations::stream_starts_with`],
/// [`stream_query`](AdvancedSessionOperations::stream_query) and
/// [`stream_raw_query`](AdvancedSessionOperations::stream_raw_query) (C#'s
/// `IAsyncEnumerator<StreamResult<T>>`).
///
/// Read it with `StreamExt`/`TryStreamExt` from the `futures` or `futures-util` crate. It
/// ends after the last result, or after the first error reading the response. A result
/// that doesn't deserialize as `T` is an error item; the stream goes on after it.
///
/// The response holds an HTTP connection until the stream is read to the end or dropped:
/// drop it to stop early. It doesn't borrow the session.
pub struct StreamResults<T> {
    // A mutex only to make the stream `Sync`; it is only reached through `&mut self`
    // (`get_mut`), so it is never locked.
    inner: Mutex<BoxStream<'static, Result<StreamResult<T>>>>,
    statistics: Option<StreamQueryStatistics>,
}

impl<T: Document> StreamResults<T> {
    fn new(results: YieldStreamResults, mut conversion: EntityConversion) -> Self {
        let statistics = results.statistics().cloned();
        let inner = results
            .into_stream()
            .map(move |document| {
                document.and_then(|document| {
                    conversion.after_stream_executed(&document);
                    conversion.convert(document)
                })
            })
            .boxed();
        Self {
            inner: Mutex::new(inner),
            statistics,
        }
    }
}

impl<T: DeserializeOwned + Send + 'static> StreamResults<T> {
    fn new_projected(results: YieldStreamResults, mut conversion: EntityConversion) -> Self {
        let statistics = results.statistics().cloned();
        let inner = results
            .into_stream()
            .map(move |document| {
                document.and_then(|document| {
                    conversion.after_stream_executed(&document);
                    conversion.convert_projection(document)
                })
            })
            .boxed();
        Self {
            inner: Mutex::new(inner),
            statistics,
        }
    }
}

impl<T> StreamResults<T> {
    /// Port of the `out StreamQueryStatistics` of C#'s query `StreamAsync`: the query's
    /// statistics, read before the first result. `None` for document streams.
    pub fn statistics(&self) -> Option<&StreamQueryStatistics> {
        self.statistics.as_ref()
    }
}

impl<T> Stream for StreamResults<T> {
    type Item = Result<StreamResult<T>>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.get_mut()
            .inner
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .poll_next_unpin(cx)
    }
}

impl<T> fmt::Debug for StreamResults<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamResults")
            .field("statistics", &self.statistics)
            .finish_non_exhaustive()
    }
}

/// What a stream needs from the session to turn results into entities, taken when the
/// stream starts so the stream doesn't borrow the session.
struct EntityConversion {
    conventions: DocumentConventions,
    before: Vec<Arc<BeforeConversionToEntityHandler>>,
    after: Vec<Arc<AfterConversionToEntityHandler>>,
    /// The query builder's projection (C#'s `FieldsToFetchToken`), for a single projected
    /// field.
    fields_to_fetch: Option<FieldsToFetchToken>,
    is_project_into: bool,
    /// The query builder's `AfterStreamExecuted` callbacks, run on each raw result.
    after_stream: Vec<AfterStreamCallback>,
}

/// The parts of a result's `@metadata` a stream result keeps.
struct ResultMetadata {
    metadata: Map<String, Value>,
    id: Option<String>,
    change_vector: Option<String>,
    projection: bool,
}

impl EntityConversion {
    fn new(session: &AdvancedSessionOperations) -> Self {
        Self {
            conventions: session.conventions.clone(),
            before: session.events.before_conversion_to_entity.snapshot(),
            after: session.events.after_conversion_to_entity.snapshot(),
            fields_to_fetch: None,
            is_project_into: false,
            after_stream: Vec::new(),
        }
    }

    /// The projection of the query builder that streams.
    fn with_projection(
        mut self,
        fields_to_fetch: Option<FieldsToFetchToken>,
        is_project_into: bool,
    ) -> Self {
        self.fields_to_fetch = fields_to_fetch;
        self.is_project_into = is_project_into;
        self
    }

    fn with_after_stream(mut self, callbacks: Vec<AfterStreamCallback>) -> Self {
        self.after_stream = callbacks;
        self
    }

    /// Port of `InvokeAfterStreamExecuted`: runs the callbacks on a result before it is
    /// converted.
    fn after_stream_executed(&mut self, document: &Value) {
        for callback in &mut self.after_stream {
            callback(document);
        }
    }

    /// Reads the metadata of a result (map-reduce results have no `@id` and no
    /// `@change-vector`) and runs `TrackEntity`'s check.
    fn metadata_of(document: &Value) -> Result<ResultMetadata> {
        let metadata = match document.get(metadata::KEY) {
            Some(Value::Object(metadata)) => metadata.clone(),
            _ => {
                return Err(Error::invalid_operation(format!(
                    "Document does not contain '{}' field.",
                    metadata::KEY
                )));
            }
        };
        let id = metadata
            .get(metadata::ID)
            .and_then(Value::as_str)
            .map(str::to_owned);
        let change_vector = metadata
            .get(metadata::CHANGE_VECTOR)
            .and_then(Value::as_str)
            .map(str::to_owned);
        let projection = metadata
            .get(metadata::PROJECTION)
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if let Some(id) = id.as_deref()
            && !projection
            && !id.is_empty()
            && change_vector.is_none()
        {
            // Port of TrackEntity's check.
            return Err(Error::invalid_operation(format!(
                "Document {id} must have Change Vector"
            )));
        }
        Ok(ResultMetadata {
            metadata,
            id,
            change_vector,
            projection,
        })
    }

    /// Deserializes a projected result, picking the field of a single-field projection
    /// (`QueryOperation.Deserialize`). A time-series stream sends a result's entries as an
    /// array (`TimeSeriesStreamEnumerator`); they become the `Results` of the time-series
    /// result.
    fn deserialize_projection<T: DeserializeOwned>(
        &self,
        id: Option<&str>,
        mut document: Value,
    ) -> Result<T> {
        if let Value::Object(fields) = &mut document {
            for (name, value) in fields.iter_mut() {
                if name.starts_with(QUERY_FUNCTION) && value.is_array() {
                    let entries = value.take();
                    let count = entries.as_array().map_or(0, Vec::len);
                    *value = serde_json::json!({ "Count": count, "Results": entries });
                }
            }
        }
        deserialize_projection(
            self.fields_to_fetch.as_ref(),
            self.is_project_into,
            id,
            document,
        )
    }

    /// Port of `CreateStreamResult<T>` for a projection type (`select_fields::<P>`,
    /// `as_projection::<P>`): no conversion events, as for query projections.
    fn convert_projection<T: DeserializeOwned>(&self, document: Value) -> Result<StreamResult<T>> {
        let ResultMetadata {
            metadata,
            id,
            change_vector,
            projection,
        } = Self::metadata_of(&document)?;
        let value = if projection {
            self.deserialize_projection(id.as_deref(), document)?
        } else {
            deserialize_entity(&document, id.as_deref().unwrap_or_default())?
        };
        Ok(StreamResult {
            id,
            change_vector,
            metadata,
            document: value,
        })
    }

    /// Port of `CreateStreamResult<T>` with `QueryOperation.Deserialize` and the no-tracking
    /// path of `TrackEntity`: the conversion events run, and documents (not projections)
    /// with an id get it in their identity field.
    fn convert<T: Document>(&self, mut document: Value) -> Result<StreamResult<T>> {
        let ResultMetadata {
            metadata,
            id,
            change_vector,
            projection,
        } = Self::metadata_of(&document)?;
        let id_text = id.as_deref().unwrap_or_default();

        if !self.before.is_empty() {
            let entity_type = entity_type_of::<T>();
            for handler in &self.before {
                handler(&mut BeforeConversionToEntityEvent {
                    id: id_text,
                    entity_type,
                    document: &mut document,
                });
            }
        }
        let mut entity: T = if projection && self.fields_to_fetch.is_some() {
            self.deserialize_projection(id.as_deref(), document.clone())?
        } else {
            deserialize_entity(&document, id_text)?
        };
        // TrySetIdentity, as GenerateEntityIdOnTheClient.TrySetIdentity does for loads.
        if !projection
            && !id_text.is_empty()
            && (!T::DESCRIPTOR.dynamic || self.conventions.add_id_field_to_dynamic_objects())
        {
            entity.set_identity(id_text);
        }
        for handler in &self.after {
            handler(&mut AfterConversionToEntityEvent {
                id: id_text,
                document: &document,
                entity: &mut entity,
            });
        }
        Ok(StreamResult {
            id,
            change_vector,
            metadata,
            document: entity,
        })
    }
}

/// A command that keeps the raw JSON response of another command, for the loads that write
/// it to a stream.
struct RawResponseCommand<C> {
    inner: C,
    body: Option<Bytes>,
}

impl<C: RavenCommand> RavenCommand for RawResponseCommand<C> {
    type Result = Option<Bytes>;

    fn is_read_request(&self) -> bool {
        self.inner.is_read_request()
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        self.inner.create_request(node)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.body = response.map(Bytes::copy_from_slice);
        Ok(())
    }

    fn into_result(self) -> Option<Bytes> {
        self.body
    }
}

/// Writes all of `bytes` to `output` (`AsyncWriteExt::write_all`, without tokio's `io-util`).
async fn write_all<W>(output: &mut W, mut bytes: &[u8]) -> Result<()>
where
    W: AsyncWrite + Unpin + ?Sized,
{
    while !bytes.is_empty() {
        let written = std::future::poll_fn(|cx| Pin::new(&mut *output).poll_write(cx, bytes))
            .await
            .map_err(write_error)?;
        if written == 0 {
            return Err(write_error(std::io::ErrorKind::WriteZero.into()));
        }
        bytes = &bytes[written..];
    }
    Ok(())
}

/// Flushes `output` (`AsyncWriteExt::flush`).
async fn flush<W>(output: &mut W) -> Result<()>
where
    W: AsyncWrite + Unpin + ?Sized,
{
    std::future::poll_fn(|cx| Pin::new(&mut *output).poll_flush(cx))
        .await
        .map_err(write_error)
}

/// A failure of the caller's output (C#'s `IOException` from `Stream.WriteAsync`). The crate
/// has no I/O error variant; it is reported as a transport error without a URL.
fn write_error(error: std::io::Error) -> Error {
    Error::Transport {
        url: String::new(),
        message: format!("Could not write to the output stream: {error}"),
        source: Box::new(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::DocumentStore;
    use crate::documents::session::SessionOptions;
    use serde::Deserialize;

    #[derive(Debug, Default, Serialize, Deserialize, crate::Document)]
    #[serde(rename_all = "PascalCase")]
    struct User {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        name: String,
    }

    fn store() -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .unwrap()
    }

    fn conversion(session: &AdvancedSessionOperations) -> EntityConversion {
        EntityConversion::new(session)
    }

    #[test]
    fn converts_documents_projections_and_reduce_results() {
        let store = store();
        let mut session = store.open_session().unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let before = calls.clone();
        let _before = session
            .advanced()
            .on_before_conversion_to_entity(move |event| {
                before.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                event.document_mut()["Name"] = Value::from("changed");
            });
        let after = calls.clone();
        let _after = session
            .advanced()
            .on_after_conversion_to_entity(move |event| {
                assert!(event.entity::<User>().is_some());
                after.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            });
        let conversion = conversion(session.advanced());

        let document = serde_json::json!({
            "Name": "John",
            "@metadata": { "@id": "users/1-A", "@change-vector": "A:1-x", "@collection": "Users" }
        });
        let result = conversion.convert::<User>(document).unwrap();
        assert_eq!(result.id.as_deref(), Some("users/1-A"));
        assert_eq!(result.change_vector.as_deref(), Some("A:1-x"));
        assert_eq!(result.metadata["@collection"], "Users");
        assert_eq!(result.document.id.as_deref(), Some("users/1-A"));
        assert_eq!(result.document.name, "changed");
        assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 2);

        // Projections keep their own fields; the identity isn't set.
        let projection = serde_json::json!({
            "Name": "John",
            "@metadata": { "@id": "users/1-A", "@projection": true }
        });
        let result = conversion.convert::<User>(projection).unwrap();
        assert_eq!(result.id.as_deref(), Some("users/1-A"));
        assert_eq!(result.change_vector, None);
        assert_eq!(result.document.id, None);

        // Map-reduce results have no id.
        let reduce = serde_json::json!({ "Name": "x", "@metadata": {} });
        let result = conversion.convert::<User>(reduce).unwrap();
        assert_eq!(result.id, None);
        assert_eq!(result.document.id, None);
    }

    #[test]
    fn conversion_errors_follow_csharp() {
        let store = store();
        let mut session = store.open_session().unwrap();
        let conversion = conversion(session.advanced());
        let error = conversion
            .convert::<User>(serde_json::json!({ "Name": "x" }))
            .unwrap_err();
        assert!(error.to_string().contains("'@metadata'"));
        let error = conversion
            .convert::<User>(serde_json::json!({ "@metadata": { "@id": "users/1" } }))
            .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Document users/1 must have Change Vector"
        );
        let error = conversion
            .convert::<User>(serde_json::json!({
                "Name": 5,
                "@metadata": { "@id": "users/1", "@change-vector": "A:1" }
            }))
            .unwrap_err();
        assert!(matches!(error, Error::InvalidData { .. }));
    }

    #[test]
    fn dynamic_documents_get_their_id_when_the_convention_says_so() {
        let store = store();
        let mut session = store
            .open_session_with(SessionOptions::new().no_tracking(true))
            .unwrap();
        let conversion = conversion(session.advanced());
        let document = serde_json::json!({
            "Name": "x",
            "@metadata": { "@id": "users/1", "@change-vector": "A:1" }
        });
        let result = conversion.convert::<Value>(document).unwrap();
        let expected = session
            .advanced()
            .conventions()
            .add_id_field_to_dynamic_objects();
        assert_eq!(result.document.get("Id").is_some(), expected);
    }

    #[tokio::test]
    async fn results_are_converted_while_streamed() {
        let store = store();
        let mut session = store.open_session().unwrap();
        let body = br#"{"Results":[{"Name":"a","@metadata":{"@id":"users/1","@change-vector":"A:1"}},{"Name":7,"@metadata":{"@id":"users/2","@change-vector":"A:2"}},{"Name":"c","@metadata":{"@id":"users/3","@change-vector":"A:3"}}]}"#;
        let results = YieldStreamResults::for_test(body).await;
        let stream = StreamResults::<User>::new(results, EntityConversion::new(session.advanced()));
        assert!(stream.statistics().is_none());
        assert!(format!("{stream:?}").contains("StreamResults"));
        let items: Vec<Result<StreamResult<User>>> = stream.collect().await;
        assert_eq!(items.len(), 3);
        assert_eq!(items[0].as_ref().unwrap().document.name, "a");
        assert!(items[1].is_err());
        assert_eq!(items[2].as_ref().unwrap().document.name, "c");
    }

    #[tokio::test]
    async fn writes_to_any_async_write() {
        let mut output: Vec<u8> = Vec::new();
        write_all(&mut output, b"abc").await.unwrap();
        flush(&mut output).await.unwrap();
        assert_eq!(output, b"abc");
    }

    #[test]
    fn builders_are_described_and_futures_are_send() {
        fn assert_send<T: Send>(_: &T) {}
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<StreamResults<User>>();
        assert_send_sync::<StreamQueryStatistics>();
        let store = store();
        let mut session = store.open_session().unwrap();
        let builder = session
            .advanced()
            .stream_starts_with::<User>("users/")
            .matches("a*")
            .start(1)
            .page_size(2)
            .start_after("users/0");
        assert!(format!("{builder:?}").contains("users/0"));
        assert_send(&builder.into_future());
        let builder = session
            .advanced()
            .stream_raw_query::<User>("from Users")
            .add_parameter("p", 1)
            .index_name("Users");
        assert!(format!("{builder:?}").contains("Users"));
        assert_send(&builder.into_future());
        let mut output = Vec::new();
        let builder = session
            .advanced()
            .stream_into(IndexQuery::new("from Users"), &mut output)
            .index_name("Users");
        assert!(format!("{builder:?}").contains("from Users"));
        assert_send(&builder.into_future());
        let mut output = Vec::new();
        let builder = session
            .advanced()
            .load_starting_with_into_stream("users/", &mut output)
            .matches("a")
            .exclude("b")
            .start(1)
            .page_size(2)
            .start_after("c");
        assert!(format!("{builder:?}").contains("users/"));
        assert_send(&builder.into_future());
        let mut output = Vec::new();
        assert_send(
            &session
                .advanced()
                .load_into_stream(["users/1"], &mut output),
        );
    }

    #[tokio::test]
    async fn query_streams_refuse_waiting_for_non_stale_results() {
        let store = store();
        let mut session = store.open_session().unwrap();
        let query = IndexQuery::new("from Users").wait_for_non_stale_results(None);
        let error = session
            .advanced()
            .stream_query::<User>(query)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::NotSupported { .. }));
        assert_eq!(session.advanced().number_of_requests(), 0);
        // Parameters that don't serialize fail when awaited.
        struct Bad;
        impl Serialize for Bad {
            fn serialize<S: serde::Serializer>(
                &self,
                _: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                Err(serde::ser::Error::custom("no"))
            }
        }
        let error = session
            .advanced()
            .stream_raw_query::<User>("from Users")
            .add_parameter("p", Bad)
            .await
            .unwrap_err();
        assert!(matches!(error, Error::Serialization { .. }));
    }
}
