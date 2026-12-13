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
//! streams two ways (port of `AsyncDocumentSession.TimeSeriesStream.cs`):
//! - [`DocumentQuery::stream_time_series`](super::DocumentQuery::stream_time_series) (and
//!   [`RawDocumentQuery::stream_time_series`](super::RawDocumentQuery::stream_time_series))
//!   gives [`TimeSeriesStreamResults`]: a [`TimeSeriesStreamResult`] per document, whose
//!   entries are a [`TimeSeriesEntryStream`] read from the response one by one (C#'s
//!   `TimeSeriesStreamResult<T>.Result.StreamAsync`), so a long series is never in memory.
//! - `stream()` reads each result whole, as the other projections: a [`StreamResult`] of a
//!   [`TimeSeriesRawResult`](crate::documents::queries::time_series::TimeSeriesRawResult) or
//!   [`TimeSeriesAggregationResult`](crate::documents::queries::time_series::TimeSeriesAggregationResult)
//!   (C#'s `Result.Results`, which materializes the stream).
//!
//! One time series of one document streams from its session handle
//! ([`SessionDocumentTimeSeries::stream`](super::SessionDocumentTimeSeries::stream) and the
//! typed, rollup and incremental handles), also as a [`TimeSeriesEntryStream`].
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
use super::operations::stream_operation::{
    StreamOperation, TimeSeriesStreamEvent, YieldStreamResults, YieldTimeSeriesStreamResults,
};
use super::stream_query_statistics::StreamQueryStatistics;
use super::tokens::FieldsToFetchToken;
use crate::constants::documents::metadata;
use crate::constants::time_series::QUERY_FUNCTION;
use crate::documents::commands::{
    GetDocumentsCommand, StreamResult, StreamResultResponse, TimeSeriesStreamResult,
};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::time_series::{TimeSeriesEntry, TimeSeriesEntryType};
use crate::documents::queries::IndexQuery;
use crate::documents::queries::time_series::TimeSeriesQueryStreamResult;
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
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Context, Poll, Wake, Waker};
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
        let (operation, response) = self.send_query_stream(query, index_name).await?;
        operation.set_result(response).await
    }

    /// Sends a query stream request and returns its response, not read yet.
    async fn send_query_stream(
        &mut self,
        query: IndexQuery,
        index_name: Option<&str>,
    ) -> Result<(StreamOperation, StreamResultResponse)> {
        let mut operation = StreamOperation::new();
        let mut command = operation.create_query_request(self, query)?;
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        let response = StreamOperation::ensure_is_acceptable(index_name, command.into_result())?;
        Ok((operation, response))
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

/// Port of `TimeSeriesStreamInternalAsync` for a query builder: streams a time-series query
/// result by result and entry by entry.
pub(crate) async fn stream_time_series<R: TimeSeriesQueryStreamResult>(
    parts: QueryStreamParts<'_>,
) -> Result<TimeSeriesStreamResults<R>> {
    let QueryStreamParts {
        session,
        index_query,
        index_name,
        after_stream_executed,
        ..
    } = parts;
    let (operation, response) = session
        .send_query_stream(index_query, index_name.as_deref())
        .await?;
    let results = operation.set_result_for_time_series(response).await?;
    Ok(TimeSeriesStreamResults::new(results, after_stream_executed))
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

/// Locks a mutex of this module; a panic while it was held leaves nothing half-done.
fn lock<T: ?Sized>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The entries of a time series, read from the response one by one as it arrives (C#'s
/// `TimeSeriesStreamEnumerator<T>`), as `E`:
/// [`TimeSeriesEntry`], the typed
/// [`TypedTimeSeriesEntry<V>`](crate::documents::operations::time_series::TypedTimeSeriesEntry)
/// and [`TimeSeriesRollupEntry<V>`](crate::documents::operations::time_series::TimeSeriesRollupEntry),
/// or the ranges of an aggregating query.
///
/// It comes from the `stream()` of a session's time-series handle
/// ([`SessionDocumentTimeSeries::stream`](super::SessionDocumentTimeSeries::stream)) and as
/// the [`entries`](TimeSeriesStreamResult::entries) of each result of a streamed time-series
/// query ([`DocumentQuery::stream_time_series`](super::DocumentQuery::stream_time_series)).
///
/// Read it with `StreamExt`/`TryStreamExt` from the `futures` or `futures-util` crate. Only
/// the entry being read is held in memory. It ends after the last entry, or after the first
/// error reading the response; an entry that doesn't read as `E` is an error item, and the
/// stream goes on after it.
///
/// The response holds an HTTP connection until the stream is read to the end or dropped:
/// drop it to stop early. It doesn't borrow the session.
pub struct TimeSeriesEntryStream<E> {
    // A mutex only to make the stream `Sync`; it is only reached through `&mut self`
    // (`get_mut`), so it is never locked.
    inner: Mutex<BoxStream<'static, Result<E>>>,
}

impl<E: Send + 'static> TimeSeriesEntryStream<E> {
    /// The entries whose JSON `entries` gives, each read with `convert`.
    fn new(
        entries: impl Stream<Item = Result<Bytes>> + Send + 'static,
        convert: fn(&[u8]) -> Result<E>,
    ) -> Self {
        let inner = entries
            .map(move |entry| entry.and_then(|entry| convert(&entry)))
            .boxed();
        Self {
            inner: Mutex::new(inner),
        }
    }
}

impl<E: TimeSeriesEntryType + Send + 'static> TimeSeriesEntryStream<E> {
    /// Port of `GetTimeSeriesStreamResult<TTValues>`: the entries of the response of
    /// `streams/timeseries` (a `TimeSeriesStreamOperation`), the stream of one time series
    /// of one document.
    pub(crate) fn of_document(results: YieldStreamResults) -> Self {
        Self::new(results.into_raw_stream(), entry_of_type::<E>)
    }
}

impl<E> Stream for TimeSeriesEntryStream<E> {
    type Item = Result<E>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        self.get_mut()
            .inner
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
            .poll_next_unpin(cx)
    }
}

impl<E> fmt::Debug for TimeSeriesEntryStream<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeSeriesEntryStream")
            .field("entry", &std::any::type_name::<E>())
            .finish_non_exhaustive()
    }
}

/// Reads an entry of a time-series query result (C#'s `JsonDeserializationBase` routine of
/// `TimeSeriesStreamEnumerator<T>`).
fn entry_from_json<E: DeserializeOwned>(json: &[u8]) -> Result<E> {
    serde_json::from_slice(json).map_err(|e| Error::deserialization("a time-series entry", e))
}

/// Reads an entry of a time series as one of the entry types of the session's handles.
fn entry_of_type<E: TimeSeriesEntryType>(json: &[u8]) -> Result<E> {
    E::from_entry(entry_from_json::<TimeSeriesEntry>(json)?)
}

/// The results of a streamed time-series query: a [`TimeSeriesStreamResult`] per document,
/// read from the response as it arrives, from
/// [`DocumentQuery::stream_time_series`](super::DocumentQuery::stream_time_series) and
/// [`RawDocumentQuery::stream_time_series`](super::RawDocumentQuery::stream_time_series)
/// (C#'s `IAsyncEnumerator<TimeSeriesStreamResult<T>>`).
///
/// Each result has the document's id and metadata, and its
/// [`entries`](TimeSeriesStreamResult::entries): a [`TimeSeriesEntryStream`] that reads the
/// entries from the same response, one by one. Read a result's entries before asking for
/// the next result:
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # #[derive(Debug, Default, serde::Serialize, serde::Deserialize, Document)]
/// # struct User { id: Option<String> }
/// use futures_util::TryStreamExt;
/// use ravendb_client::documents::queries::time_series::TimeSeriesRawResult;
///
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let mut results = session
///     .query::<User>()
///     .select_time_series::<TimeSeriesRawResult>("from HeartRates")
///     .stream_time_series()
///     .await?;
/// while let Some(mut result) = results.try_next().await? {
///     println!("{:?}", result.id);
///     while let Some(entry) = result.entries.try_next().await? {
///         println!("  {}: {:?}", entry.timestamp, entry.values);
///     }
/// }
/// # Ok(())
/// # }
/// ```
///
/// As in C#, asking for the next result skips the entries of the previous one that weren't
/// read; its `entries` then fail with [`Error::InvalidOperation`]. The stream ends after
/// the last result, or after the first error reading the response (an error the entries of
/// a result gave is reported here too, before the end).
///
/// The response holds an HTTP connection until the results (and the entries of the last
/// result taken) are read to the end or dropped. Neither borrows the session.
pub struct TimeSeriesStreamResults<R> {
    state: Arc<Mutex<TimeSeriesStreamState>>,
    // A mutex only to make the stream `Sync`; it is only reached through `&mut self`.
    after_stream: Mutex<Vec<AfterStreamCallback>>,
    statistics: Option<StreamQueryStatistics>,
    _result: PhantomData<fn() -> R>,
}

impl<R> TimeSeriesStreamResults<R> {
    fn new(results: YieldTimeSeriesStreamResults, after_stream: Vec<AfterStreamCallback>) -> Self {
        let statistics = results.statistics().cloned();
        Self {
            state: Arc::new(Mutex::new(TimeSeriesStreamState::new(
                results.into_stream().boxed(),
            ))),
            after_stream: Mutex::new(after_stream),
            statistics,
            _result: PhantomData,
        }
    }

    /// Port of the `out StreamQueryStatistics` of C#'s `StreamAsync`: the query's
    /// statistics, read before the first result.
    pub fn statistics(&self) -> Option<&StreamQueryStatistics> {
        self.statistics.as_ref()
    }
}

impl<R: TimeSeriesQueryStreamResult> Stream for TimeSeriesStreamResults<R> {
    type Item = Result<TimeSeriesStreamResult<R>>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let (document, number) = {
            let mut state = lock(&this.state);
            match std::task::ready!(state.poll_result(cx)) {
                Some(Ok(document)) => (document, state.current),
                Some(Err(error)) => return Poll::Ready(Some(Err(error))),
                None => return Poll::Ready(None),
            }
        };
        // Port of `YieldTimeSeriesStream.ResultCreator`: `InvokeAfterStreamExecuted`, then
        // `CreateTimeSeriesStreamResult`.
        let callbacks = this
            .after_stream
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        for callback in callbacks {
            callback(&document);
        }
        let result = EntityConversion::metadata_of(&document).map(|metadata| {
            let entries = TimeSeriesQueryEntries {
                state: Arc::clone(&this.state),
                number,
                done: false,
            };
            TimeSeriesStreamResult {
                id: metadata.id,
                change_vector: metadata.change_vector,
                metadata: metadata.metadata,
                entries: TimeSeriesEntryStream::new(entries, entry_from_json::<R::Entry>),
            }
        });
        Poll::Ready(Some(result))
    }
}

impl<R> fmt::Debug for TimeSeriesStreamResults<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeSeriesStreamResults")
            .field("statistics", &self.statistics)
            .finish_non_exhaustive()
    }
}

/// The response of a time-series query stream, shared by the stream of results and the
/// entries of the result it gave last (C#'s `YieldStreamResults` and its `_timeSeriesIt`,
/// which share one parser).
///
/// Whoever is polled reads the response. The lock is held only inside a poll, never while
/// waiting.
struct TimeSeriesStreamState {
    events: BoxStream<'static, Result<TimeSeriesStreamEvent>>,
    /// The number of the result read last (results are counted from 1).
    current: u64,
    /// The entries of result `current` aren't all read.
    in_entries: bool,
    /// The response was read to its end, or failed.
    ended: bool,
    /// The error the entries of a result gave when the response failed, for the stream of
    /// results to report too: it must not end as if the response were complete.
    failure: Option<String>,
    wakers: Arc<StreamWakers>,
    /// `wakers` as the waker the response is polled with.
    waker: Waker,
}

/// Who reads from a [`TimeSeriesStreamState`].
#[derive(Debug, Clone, Copy)]
enum StreamReader {
    Results,
    Entries,
}

/// The wakers of the tasks that wait for the response: the one reading results and the one
/// reading entries. The response wakes both, since either may be the one to go on (they can
/// be polled from different tasks).
#[derive(Default)]
struct StreamWakers {
    results: Mutex<Option<Waker>>,
    entries: Mutex<Option<Waker>>,
}

impl StreamWakers {
    fn slot(&self, reader: StreamReader) -> &Mutex<Option<Waker>> {
        match reader {
            StreamReader::Results => &self.results,
            StreamReader::Entries => &self.entries,
        }
    }

    fn wake_reader(&self, reader: StreamReader) {
        let waker = lock(self.slot(reader)).take();
        if let Some(waker) = waker {
            waker.wake();
        }
    }
}

impl Wake for StreamWakers {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.wake_reader(StreamReader::Results);
        self.wake_reader(StreamReader::Entries);
    }
}

impl TimeSeriesStreamState {
    fn new(events: BoxStream<'static, Result<TimeSeriesStreamEvent>>) -> Self {
        let wakers = Arc::new(StreamWakers::default());
        Self {
            events,
            current: 0,
            in_entries: false,
            ended: false,
            failure: None,
            waker: Waker::from(Arc::clone(&wakers)),
            wakers,
        }
    }

    /// Reads the next event of the response for `reader`, whose task is woken when there is
    /// more to read.
    fn poll_event(
        &mut self,
        cx: &mut Context<'_>,
        reader: StreamReader,
    ) -> Poll<Option<Result<TimeSeriesStreamEvent>>> {
        if self.ended {
            return Poll::Ready(None);
        }
        *lock(self.wakers.slot(reader)) = Some(cx.waker().clone());
        let item = self
            .events
            .poll_next_unpin(&mut Context::from_waker(&self.waker));
        if matches!(item, Poll::Ready(None | Some(Err(_)))) {
            self.ended = true;
            self.in_entries = false;
            // Nothing more will come: whoever else waits must see the end.
            self.wakers.wake_by_ref();
        }
        item
    }

    /// Port of `YieldStreamResults.MoveNextAsync` for a time-series stream: the next result
    /// (its object, holding the metadata), after skipping the entries of the previous result
    /// that weren't read (`_timeSeriesIt.DisposeAsync()`).
    fn poll_result(&mut self, cx: &mut Context<'_>) -> Poll<Option<Result<Value>>> {
        if let Some(failure) = self.failure.take() {
            return Poll::Ready(Some(Err(Error::invalid_operation(format!(
                "The stream of results ended early: reading the entries of the previous \
                 result failed: {failure}"
            )))));
        }
        loop {
            match std::task::ready!(self.poll_event(cx, StreamReader::Results)) {
                Some(Ok(TimeSeriesStreamEvent::Result(document))) => {
                    self.current += 1;
                    self.in_entries = true;
                    return Poll::Ready(Some(Ok(document)));
                }
                // we need to consume the rest of the entries before the next result
                Some(Ok(TimeSeriesStreamEvent::Entry(_))) => {}
                Some(Ok(TimeSeriesStreamEvent::EndOfEntries)) => {
                    self.in_entries = false;
                    // The entries of that result, if someone waits for them, were skipped.
                    self.wakers.wake_reader(StreamReader::Entries);
                }
                Some(Err(error)) => return Poll::Ready(Some(Err(error))),
                None => return Poll::Ready(None),
            }
        }
    }

    /// Port of `TimeSeriesStreamEnumerator.MoveNextAsync`: the JSON of the next entry of
    /// result `number`, `None` after its last one.
    fn poll_entry(&mut self, number: u64, cx: &mut Context<'_>) -> Poll<Option<Result<Bytes>>> {
        if self.current != number || !self.in_entries {
            // C#'s enumerator would read the tokens of a later result here.
            return Poll::Ready(Some(Err(Error::invalid_operation(
                "The entries of this result can no longer be read: the stream of results has \
                 moved past it (or failed). Read the entries of a result before asking for the \
                 next result.",
            ))));
        }
        match std::task::ready!(self.poll_event(cx, StreamReader::Entries)) {
            Some(Ok(TimeSeriesStreamEvent::Entry(entry))) => Poll::Ready(Some(Ok(entry))),
            Some(Ok(TimeSeriesStreamEvent::EndOfEntries)) => {
                self.in_entries = false;
                // Whoever waits for the next result can go on.
                self.wakers.wake_reader(StreamReader::Results);
                Poll::Ready(None)
            }
            // The reader gives a result only after the end of the previous one's entries.
            Some(Ok(TimeSeriesStreamEvent::Result(_))) => {
                self.ended = true;
                self.in_entries = false;
                self.wakers.wake_by_ref();
                let error = Error::invalid_response();
                self.failure = Some(error.to_string());
                Poll::Ready(Some(Err(error)))
            }
            Some(Err(error)) => {
                self.failure = Some(error.to_string());
                Poll::Ready(Some(Err(error)))
            }
            // The reader fails rather than end inside the entries.
            None => Poll::Ready(None),
        }
    }
}

/// The JSON of the entries of one result of a time-series query stream.
struct TimeSeriesQueryEntries {
    state: Arc<Mutex<TimeSeriesStreamState>>,
    /// The number of the result these entries belong to.
    number: u64,
    /// The last entry was read, or reading failed.
    done: bool,
}

impl Stream for TimeSeriesQueryEntries {
    type Item = Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        if this.done {
            return Poll::Ready(None);
        }
        let item = std::task::ready!(lock(&this.state).poll_entry(this.number, cx));
        if !matches!(item, Some(Ok(_))) {
            this.done = true;
        }
        Poll::Ready(item)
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
    use crate::documents::operations::time_series::{
        TimeSeriesRollupEntry, TimeSeriesValues, TypedTimeSeriesEntry,
    };
    use crate::documents::queries::time_series::{
        TimeSeriesAggregationResult, TimeSeriesRawResult, TypedTimeSeriesAggregationResult,
        TypedTimeSeriesRawResult,
    };
    use crate::documents::session::SessionOptions;
    use futures_util::TryStreamExt;
    use serde::Deserialize;
    use std::time::Duration;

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

    /// Captured from a 6.2.24 server: `from Users select timeseries(from Heartrate) as
    /// __timeSeriesQueryFunction`, streamed. Three results: `users/2` without entries,
    /// `users/1` with three and `users/3` with two.
    const TIME_SERIES_QUERY_BODY: &str =
        include_str!("../../../tests/fixtures/streaming/time_series_query_stream_raw.json");

    /// The same with `group by '1 month' select min(), max(), avg(), count()`.
    const TIME_SERIES_AGGREGATION_BODY: &str =
        include_str!("../../../tests/fixtures/streaming/time_series_query_stream_aggregation.json");

    /// Captured from a 6.2.24 server: `streams/timeseries` of `users/1`.
    const TIME_SERIES_BODY: &str =
        include_str!("../../../tests/fixtures/streaming/time_series_stream.json");

    /// Captured from a 6.2.24 server: `streams/timeseries` of `users/3` with
    /// `offset=-05:30:00`.
    const TIME_SERIES_OFFSET_BODY: &str =
        include_str!("../../../tests/fixtures/streaming/time_series_stream_with_offset.json");

    #[derive(Debug, Default, PartialEq)]
    struct HeartRate {
        bpm: f64,
    }

    impl TimeSeriesValues for HeartRate {
        fn value_names() -> &'static [&'static str] {
            &["Bpm"]
        }

        fn to_values(&self) -> Vec<f64> {
            vec![self.bpm]
        }

        fn from_values(values: &[f64]) -> Self {
            Self {
                bpm: values.first().copied().unwrap_or(f64::NAN),
            }
        }
    }

    /// `body` in chunks of `size` bytes.
    fn chunked(body: &str, size: usize) -> impl Stream<Item = Result<Bytes>> + Send + 'static {
        let chunks: Vec<Result<Bytes>> = body
            .as_bytes()
            .chunks(size)
            .map(|chunk| Ok(Bytes::copy_from_slice(chunk)))
            .collect();
        futures_util::stream::iter(chunks)
    }

    /// A body whose chunks the test sends when it wants.
    fn channel_body() -> (
        tokio::sync::mpsc::UnboundedSender<Result<Bytes>>,
        impl Stream<Item = Result<Bytes>> + Send + 'static,
    ) {
        let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
        let body = futures_util::stream::unfold(receiver, |mut receiver| async move {
            receiver.recv().await.map(|chunk| (chunk, receiver))
        });
        (sender, body)
    }

    async fn time_series_results<R>(
        body: impl Stream<Item = Result<Bytes>> + Send + 'static,
    ) -> TimeSeriesStreamResults<R> {
        let results = YieldTimeSeriesStreamResults::for_test(body).await.unwrap();
        TimeSeriesStreamResults::new(results, Vec::new())
    }

    async fn document_entries<E: TimeSeriesEntryType + Send + 'static>(
        body: &str,
        size: usize,
    ) -> TimeSeriesEntryStream<E> {
        let results = YieldStreamResults::for_test_chunks(chunked(body, size))
            .await
            .unwrap();
        TimeSeriesEntryStream::of_document(results)
    }

    #[tokio::test]
    async fn streams_the_entries_of_a_document_time_series() {
        for size in [1, 3, 64, 10_000] {
            let entries: Vec<TimeSeriesEntry> = document_entries(TIME_SERIES_BODY, size)
                .await
                .try_collect()
                .await
                .unwrap();
            assert_eq!(entries.len(), 3);
            assert_eq!(entries[0].tag.as_deref(), Some("watches/fitbit"));
            assert_eq!(entries[0].values, [59.0]);
            assert_eq!(
                entries[0].timestamp.to_rfc3339(),
                "2026-01-01T00:01:00+00:00"
            );
            assert_eq!(entries[1].tag, None);
            assert_eq!(entries[1].values, [79.0, 1.5]);
            assert_eq!(
                entries[2].timestamp.to_rfc3339(),
                "2026-02-01T00:03:00+00:00"
            );
            assert!(entries.iter().all(|entry| !entry.is_rollup));

            let typed: Vec<TypedTimeSeriesEntry<HeartRate>> =
                document_entries(TIME_SERIES_BODY, size)
                    .await
                    .try_collect()
                    .await
                    .unwrap();
            let rates: Vec<f64> = typed.iter().map(|entry| entry.value.bpm).collect();
            assert_eq!(rates, [59.0, 79.0, 69.0]);
        }
    }

    #[tokio::test]
    async fn an_offset_gives_local_timestamps() {
        // With an offset the server writes the shifted timestamps without a `Z`.
        assert!(TIME_SERIES_OFFSET_BODY.contains(r#""Timestamp":"2025-12-31T18:31:00.1230000","#));
        let mut entries = document_entries::<TimeSeriesEntry>(TIME_SERIES_OFFSET_BODY, 5).await;
        let entry = entries.try_next().await.unwrap().unwrap();
        assert_eq!(
            entry.timestamp.to_rfc3339(),
            "2025-12-31T18:31:00.123+00:00"
        );
        assert_eq!(entry.tag.as_deref(), Some("watches/\"odd\" ]}[{,"));
        assert_eq!(entry.values, [61.5, -0.25, 1e21]);
        assert!(entries.try_next().await.unwrap().is_none());
        // It stays ended.
        assert!(entries.try_next().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn an_entry_that_does_not_convert_is_an_error_item() {
        // Entries of a plain time series aren't rollups.
        let mut entries =
            document_entries::<TimeSeriesRollupEntry<HeartRate>>(TIME_SERIES_BODY, 16).await;
        let mut errors = 0;
        while let Some(entry) = entries.next().await {
            let error = entry.unwrap_err();
            assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
            errors += 1;
        }
        assert_eq!(errors, 3);

        // An entry that isn't one, between two that are.
        let body = r#"{"Results":[{"Timestamp":"2026-01-01T00:00:00.0000000Z","Values":[1]},{"Timestamp":12},{"Timestamp":"2026-01-01T00:01:00.0000000Z","Values":[2]},]}"#;
        let entries: Vec<Result<TimeSeriesEntry>> = document_entries(body, 7).await.collect().await;
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].as_ref().unwrap().values, [1.0]);
        let error = entries[1].as_ref().unwrap_err();
        assert!(matches!(error, Error::InvalidData { .. }), "{error:?}");
        assert!(
            error
                .to_string()
                .contains("could not read a time-series entry"),
            "{error}"
        );
        assert_eq!(entries[2].as_ref().unwrap().values, [2.0]);

        // A response that breaks off ends the stream with an error.
        let body =
            r#"{"Results":[{"Timestamp":"2026-01-01T00:00:00.0000000Z","Values":[1]},{"Timestamp""#;
        let entries: Vec<Result<TimeSeriesEntry>> = document_entries(body, 7).await.collect().await;
        assert_eq!(entries.len(), 2);
        assert!(entries[0].is_ok());
        assert!(matches!(
            entries[1].as_ref().unwrap_err(),
            Error::InvalidData { .. }
        ));
    }

    #[tokio::test]
    async fn streams_a_time_series_query_result_by_result_and_entry_by_entry() {
        for size in [1, 5, 4096] {
            let mut results =
                time_series_results::<TimeSeriesRawResult>(chunked(TIME_SERIES_QUERY_BODY, size))
                    .await;
            let statistics = results.statistics().unwrap();
            assert_eq!(statistics.index_name.as_deref(), Some("collection/Users"));
            assert_eq!(statistics.total_results, 3);

            let mut read = Vec::new();
            while let Some(mut result) = results.try_next().await.unwrap() {
                assert!(result.change_vector.is_some());
                assert_eq!(result.metadata["@projection"], true);
                let mut values = Vec::new();
                while let Some(entry) = result.entries.try_next().await.unwrap() {
                    values.push(entry.values[0]);
                }
                // It stays ended.
                assert!(result.entries.try_next().await.unwrap().is_none());
                read.push((result.id.unwrap(), values));
            }
            assert_eq!(
                read,
                [
                    ("users/2".to_owned(), vec![]),
                    ("users/1".to_owned(), vec![59.0, 79.0, 69.0]),
                    ("users/3".to_owned(), vec![61.5, 70.0]),
                ]
            );
            // It stays ended.
            assert!(results.try_next().await.unwrap().is_none());
        }
    }

    #[tokio::test]
    async fn streams_typed_entries_and_aggregated_ranges() {
        let mut results = time_series_results::<TypedTimeSeriesRawResult<HeartRate>>(chunked(
            TIME_SERIES_QUERY_BODY,
            9,
        ))
        .await;
        let mut rates = Vec::new();
        while let Some(result) = results.try_next().await.unwrap() {
            let entries: Vec<TypedTimeSeriesEntry<HeartRate>> =
                result.entries.try_collect().await.unwrap();
            rates.extend(entries.iter().map(|entry| entry.value.bpm));
        }
        assert_eq!(rates, [59.0, 79.0, 69.0, 61.5, 70.0]);

        let mut results = time_series_results::<TimeSeriesAggregationResult>(chunked(
            TIME_SERIES_AGGREGATION_BODY,
            9,
        ))
        .await;
        let mut ranges = Vec::new();
        while let Some(result) = results.try_next().await.unwrap() {
            let id = result.id.clone().unwrap();
            let read: Vec<_> = result.entries.try_collect().await.unwrap();
            ranges.extend(read.into_iter().map(|range| (id.clone(), range)));
        }
        assert_eq!(ranges.len(), 4);
        let (id, range) = &ranges[0];
        assert_eq!(id, "users/1");
        assert_eq!(range.from.to_rfc3339(), "2026-01-01T00:00:00+00:00");
        assert_eq!(range.to.to_rfc3339(), "2026-02-01T00:00:00+00:00");
        assert_eq!(range.count.as_deref(), Some(&[2, 1][..]));
        assert_eq!(range.min.as_deref(), Some(&[59.0, 1.5][..]));
        assert_eq!(range.max.as_deref(), Some(&[79.0, 1.5][..]));
        assert_eq!(range.average.as_deref(), Some(&[69.0, 1.5][..]));
        assert_eq!(range.sum, None);

        let mut results = time_series_results::<TypedTimeSeriesAggregationResult<HeartRate>>(
            chunked(TIME_SERIES_AGGREGATION_BODY, 9),
        )
        .await;
        let mut maxima = Vec::new();
        while let Some(mut result) = results.try_next().await.unwrap() {
            while let Some(range) = result.entries.try_next().await.unwrap() {
                maxima.push(range.max().unwrap().bpm);
                assert!(range.count().unwrap().bpm >= 1.0);
                assert!(range.last().is_err());
            }
        }
        assert_eq!(maxima, [79.0, 69.0, 61.5, 70.0]);
    }

    #[tokio::test]
    async fn the_next_result_skips_the_entries_that_were_not_read() {
        let mut results =
            time_series_results::<TimeSeriesRawResult>(chunked(TIME_SERIES_QUERY_BODY, 11)).await;
        let empty = results.try_next().await.unwrap().unwrap();
        assert_eq!(empty.id.as_deref(), Some("users/2"));
        // Not read at all.
        let mut first = results.try_next().await.unwrap().unwrap();
        assert_eq!(first.id.as_deref(), Some("users/1"));
        // Read in part.
        let entry = first.entries.try_next().await.unwrap().unwrap();
        assert_eq!(entry.values, [59.0]);
        let mut second = results.try_next().await.unwrap().unwrap();
        assert_eq!(second.id.as_deref(), Some("users/3"));

        // The entries of the results the stream moved past fail once, then end.
        for mut entries in [empty.entries, first.entries] {
            let error = entries.try_next().await.unwrap_err();
            assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
            assert!(
                error.to_string().contains("can no longer be read"),
                "{error}"
            );
            assert!(entries.try_next().await.unwrap().is_none());
        }

        // The entries of the current result are whole.
        let entry = second.entries.try_next().await.unwrap().unwrap();
        assert_eq!(entry.values, [61.5, -0.25, 1e21]);
        assert_eq!(entry.tag.as_deref(), Some("watches/\"odd\" ]}[{,"));
        // The entries can outlive the stream of results.
        drop(results);
        let entry = second.entries.try_next().await.unwrap().unwrap();
        assert_eq!(entry.values, [70.0]);
        assert!(second.entries.try_next().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn the_end_of_the_results_also_ends_unread_entries() {
        let mut results =
            time_series_results::<TimeSeriesRawResult>(chunked(TIME_SERIES_QUERY_BODY, 11)).await;
        let mut last = None;
        while let Some(result) = results.try_next().await.unwrap() {
            last = Some(result);
        }
        let mut last = last.unwrap();
        assert_eq!(last.id.as_deref(), Some("users/3"));
        let error = last.entries.try_next().await.unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
        assert!(last.entries.try_next().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn time_series_streams_run_the_after_stream_callbacks_and_are_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<TimeSeriesStreamResults<TimeSeriesRawResult>>();
        assert_send_sync::<TimeSeriesStreamResult<TimeSeriesRawResult>>();
        assert_send_sync::<TimeSeriesStreamResult<TypedTimeSeriesAggregationResult<HeartRate>>>();
        assert_send_sync::<TimeSeriesEntryStream<TimeSeriesEntry>>();

        let seen = Arc::new(Mutex::new(Vec::new()));
        let callback: AfterStreamCallback = {
            let seen = Arc::clone(&seen);
            Box::new(move |document: &Value| {
                lock(&seen).push(document["@metadata"]["@id"].as_str().unwrap().to_owned());
            })
        };
        let results = YieldTimeSeriesStreamResults::for_test(chunked(TIME_SERIES_QUERY_BODY, 64))
            .await
            .unwrap();
        let mut results =
            TimeSeriesStreamResults::<TimeSeriesRawResult>::new(results, vec![callback]);
        let debug = format!("{results:?}");
        assert!(debug.contains("collection/Users"), "{debug}");
        let result = results.try_next().await.unwrap().unwrap();
        let debug = format!("{result:?}");
        assert!(debug.contains("users/2"), "{debug}");
        assert!(debug.contains("TimeSeriesEntryStream"), "{debug}");
        assert_eq!(*lock(&seen), ["users/2"]);
        while results.try_next().await.unwrap().is_some() {}
        assert_eq!(*lock(&seen), ["users/2", "users/1", "users/3"]);
    }

    /// The statistics and the start of the results of a query stream.
    const QUERY_START: &str = r#"{"ResultEtag":1,"IsStale":false,"IndexName":"collection/Users","TotalResults":2,"IndexTimestamp":"0001-01-01T00:00:00.0000000Z","Results":["#;

    #[tokio::test]
    async fn a_failing_response_fails_the_entries_and_then_the_results() {
        let (sender, body) = channel_body();
        let start = format!(
            r#"{QUERY_START}{{"@metadata":{{"@id":"users/1","@projection":true}},"ts":[{{"Timestamp":"2026-01-01T00:00:00.0000000Z","Values":[1]}},"#
        );
        sender.send(Ok(Bytes::from(start))).unwrap();
        sender
            .send(Err(Error::invalid_operation("connection reset")))
            .unwrap();
        let mut results = time_series_results::<TimeSeriesRawResult>(body).await;
        let mut result = results.try_next().await.unwrap().unwrap();
        let entry = result.entries.try_next().await.unwrap().unwrap();
        assert_eq!(entry.values, [1.0]);
        let error = result.entries.try_next().await.unwrap_err();
        assert!(error.to_string().contains("connection reset"), "{error}");
        assert!(result.entries.try_next().await.unwrap().is_none());
        // The results don't end as if the response were complete.
        let error = results.try_next().await.unwrap_err();
        assert!(error.to_string().contains("connection reset"), "{error}");
        assert!(results.try_next().await.unwrap().is_none());

        // When the results meet the failure, the entries are over too.
        let (sender, body) = channel_body();
        let start = format!(
            r#"{QUERY_START}{{"@metadata":{{"@id":"users/1","@projection":true}},"ts":[{{"Values":[1]}}"#
        );
        sender.send(Ok(Bytes::from(start))).unwrap();
        drop(sender);
        let mut results = time_series_results::<TimeSeriesRawResult>(body).await;
        let mut result = results.try_next().await.unwrap().unwrap();
        let error = results.try_next().await.unwrap_err();
        assert!(matches!(error, Error::InvalidData { .. }), "{error:?}");
        assert!(results.try_next().await.unwrap().is_none());
        assert!(result.entries.try_next().await.is_err());
        assert!(result.entries.try_next().await.unwrap().is_none());
    }

    #[tokio::test]
    async fn results_and_entries_can_wait_in_different_tasks() {
        let wait = Duration::from_secs(10);
        let (sender, body) = channel_body();
        let start =
            format!(r#"{QUERY_START}{{"@metadata":{{"@id":"users/1","@projection":true}},"ts":["#);
        sender.send(Ok(Bytes::from(start))).unwrap();
        let mut results = time_series_results::<TimeSeriesRawResult>(body).await;
        let result = results.try_next().await.unwrap().unwrap();

        // The entries wait for the response in one task...
        let entries = tokio::spawn(async move {
            let entries: Vec<TimeSeriesEntry> = result.entries.try_collect().await?;
            Ok::<_, Error>(entries.len())
        });
        tokio::task::yield_now().await;
        // ...which the response wakes when more arrives.
        for chunk in [
            r#"{"Timestamp":"2026-01-01T00:00:00.0000000Z","#,
            r#""Values":[1]},{"Timestamp":"2026-01-01T00:01:00.0000000Z","Values":[2]}"#,
            r#"]},{"@metadata":{"@id":"users/2","@projection":true},"ts":["#,
        ] {
            sender
                .send(Ok(Bytes::from_static(chunk.as_bytes())))
                .unwrap();
            tokio::task::yield_now().await;
        }
        let read = tokio::time::timeout(wait, entries).await.unwrap().unwrap();
        assert_eq!(read.unwrap(), 2);

        // The next result, whose entries wait in a task while another asks for the result
        // after it: the entries are skipped, and both tasks are woken.
        let mut result = tokio::time::timeout(wait, results.try_next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        assert_eq!(result.id.as_deref(), Some("users/2"));
        let entries = tokio::spawn(async move {
            let mut read = 0;
            let mut failed = false;
            while let Some(entry) = result.entries.next().await {
                match entry {
                    Ok(_) => read += 1,
                    Err(_) => failed = true,
                }
            }
            (read, failed)
        });
        tokio::task::yield_now().await;
        let next = tokio::spawn(async move {
            let next = results.try_next().await;
            (next, results)
        });
        tokio::task::yield_now().await;
        for chunk in [
            r#"{"Timestamp":"2026-01-01T00:00:00.0000000Z","Values":[1]},"#,
            r#"{"Timestamp":"2026-01-01T00:01:00.0000000Z","Values":[2]}]}"#,
            r#",{"@metadata":{"@id":"users/3","@projection":true},"ts":[]}]}"#,
        ] {
            sender
                .send(Ok(Bytes::from_static(chunk.as_bytes())))
                .unwrap();
            tokio::task::yield_now().await;
        }
        let (next, mut results) = tokio::time::timeout(wait, next).await.unwrap().unwrap();
        assert_eq!(next.unwrap().unwrap().id.as_deref(), Some("users/3"));
        // Whichever task read an entry, none was read twice, and the entries ended.
        let (read, failed) = tokio::time::timeout(wait, entries).await.unwrap().unwrap();
        assert!(read <= 2, "{read}");
        assert!(failed || read == 2, "read {read}, failed {failed}");
        let end = tokio::time::timeout(wait, results.try_next())
            .await
            .unwrap();
        assert!(end.unwrap().is_none());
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
