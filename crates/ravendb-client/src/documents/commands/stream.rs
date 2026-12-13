//! Port of `Raven.Client/Documents/Commands/StreamCommand.cs` and `StreamResult.cs`.
//!
//! C#'s `StreamResult` (the HTTP response of a stream request) is [`StreamResultResponse`]
//! here, as in the Node.js client: Rust can't have `StreamResult` and `StreamResult<T>` side
//! by side. `AbstractStreamResult` is folded into [`StreamResult<T>`] and
//! [`TimeSeriesStreamResult<R>`].

use crate::documents::queries::time_series::TimeSeriesQueryStreamResult;
use crate::documents::session::TimeSeriesEntryStream;
use crate::exceptions::Result;
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, ResponseDisposeHandling, ResponseType,
    ServerNode,
};
use bytes::Bytes;
use futures_util::Stream;
use http::{HeaderMap, StatusCode};
use serde_json::{Map, Value};
use std::fmt;

/// Port of `StreamResult` (the untyped one): the response of a stream request, whose body is
/// read while it arrives.
///
/// The body holds an HTTP connection until it is read to the end or dropped.
///
/// C# wraps the body in a `StreamWithTimeout`, which fails a read that waits too long for
/// data. That is not ported (as for attachments): the request timeout covers the response
/// headers, and a caller who wants a deadline for the content wraps the reads in
/// `tokio::time::timeout`.
#[non_exhaustive]
pub struct StreamResultResponse {
    /// Port of `Response`: the HTTP status.
    pub status: StatusCode,
    /// Port of `Response`: the HTTP headers.
    pub headers: HeaderMap,
    response: RavenResponse,
}

impl StreamResultResponse {
    pub(crate) fn new(response: RavenResponse) -> Self {
        Self {
            status: response.status(),
            headers: response.headers().clone(),
            response,
        }
    }

    /// Port of `Stream`: the (decompressed) body as a stream of chunks.
    pub fn into_stream(self) -> impl Stream<Item = Result<Bytes>> + Send + 'static {
        self.response.into_stream()
    }
}

impl fmt::Debug for StreamResultResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamResultResponse")
            .field("status", &self.status)
            .field("url", &self.response.url())
            .finish_non_exhaustive()
    }
}

/// Port of `StreamResult<TType>` (with `AbstractStreamResult`): one result of a stream, its
/// id, change vector and metadata, and the document (or projection) as a `T`.
///
/// Results of map-reduce indexes and projections have no id and no change vector.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct StreamResult<T> {
    /// Port of `Id`: the document id, from `@metadata.@id`.
    pub id: Option<String>,
    /// Port of `ChangeVector`: the document's change vector (when it has an id).
    pub change_vector: Option<String>,
    /// Port of `Metadata`: the document's `@metadata`.
    pub metadata: Map<String, Value>,
    /// Port of `Document`: the document deserialized to `T`. Streamed entities are not
    /// tracked by the session.
    pub document: T,
}

/// Port of `TimeSeriesStreamResult<TType>` (with `AbstractStreamResult`): one result of a
/// streamed time-series query
/// ([`DocumentQuery::stream_time_series`](crate::documents::session::DocumentQuery::stream_time_series)):
/// the document's id, change vector and metadata, and the entries of its time series, read
/// from the response one by one.
///
/// `R` is the result type the query selected
/// ([`TimeSeriesRawResult`](crate::documents::queries::time_series::TimeSeriesRawResult),
/// [`TimeSeriesAggregationResult`](crate::documents::queries::time_series::TimeSeriesAggregationResult)
/// or a typed form); the entries are its
/// [`Entry`](TimeSeriesQueryStreamResult::Entry) type.
#[non_exhaustive]
pub struct TimeSeriesStreamResult<R: TimeSeriesQueryStreamResult> {
    /// Port of `Id`: the document id, from `@metadata.@id`.
    pub id: Option<String>,
    /// Port of `ChangeVector`: the document's change vector (when it has an id).
    pub change_vector: Option<String>,
    /// Port of `Metadata`: the document's `@metadata`.
    pub metadata: Map<String, Value>,
    /// Port of `Result` (its `StreamAsync`): the entries of the document's time series (the
    /// ranges, for an aggregating query), read as they arrive. Read them before asking for
    /// the next result; see
    /// [`TimeSeriesStreamResults`](crate::documents::session::TimeSeriesStreamResults).
    pub entries: TimeSeriesEntryStream<R::Entry>,
}

impl<R: TimeSeriesQueryStreamResult> fmt::Debug for TimeSeriesStreamResult<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TimeSeriesStreamResult")
            .field("id", &self.id)
            .field("change_vector", &self.change_vector)
            .field("metadata", &self.metadata)
            .field("entries", &self.entries)
            .finish()
    }
}

/// Port of `StreamCommand`: `GET /databases/{db}/{url}` for a stream of documents, with the
/// body read as it arrives. The result is `None` when the server answers 404.
///
/// The session builds the URL (`streams/docs?…`); use
/// [`AdvancedSessionOperations::stream_starts_with`](crate::documents::session::AdvancedSessionOperations::stream_starts_with)
/// to read the results.
#[derive(Debug)]
pub struct StreamCommand {
    url: String,
    result: Option<StreamResultResponse>,
}

impl StreamCommand {
    /// Port of `StreamCommand(url)`: `url` is relative to the database, such as
    /// `streams/docs?startsWith=users%2F&`.
    pub fn new(url: impl Into<String>) -> Self {
        Self {
            url: url.into(),
            result: None,
        }
    }

    /// The URL relative to the database.
    pub fn url(&self) -> &str {
        &self.url
    }
}

impl RavenCommand for StreamCommand {
    type Result = Option<StreamResultResponse>;

    fn is_read_request(&self) -> bool {
        true
    }

    // C# says `Empty` and overrides `ProcessResponse`; `Raw` keeps the response out of the
    // HTTP cache and the fastest-node speed test the same way, and passes `None` for a 404
    // as C# leaves `Result` null.
    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/{}",
            node.url, node.database, self.url
        )))
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        self.result = response.map(StreamResultResponse::new);
        Ok(())
    }

    async fn process_response(
        &mut self,
        _cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        self.result = Some(StreamResultResponse::new(response));
        Ok(ResponseDisposeHandling::Manually)
    }

    fn into_result(self) -> Option<StreamResultResponse> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::StreamExt;

    #[test]
    fn builds_the_url_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let command = StreamCommand::new("streams/docs?startsWith=users%2F&");
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/streams/docs?startsWith=users%2F&"
        );
        assert!(request.body.is_none());
        assert!(command.is_read_request());
        assert_eq!(command.response_type(), ResponseType::Raw);
    }

    #[tokio::test]
    async fn keeps_the_response_and_reports_404_as_none() {
        let mut command = StreamCommand::new("streams/docs?");
        let response = RavenResponse::from_bytes(
            "http://a/databases/db/streams/docs?",
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from_static(b"{\"Results\":[]}"),
        );
        let handling = command
            .process_response(&HttpCache::new(1024), response, "u")
            .await
            .unwrap();
        assert_eq!(handling, ResponseDisposeHandling::Manually);
        let result = command.into_result().unwrap();
        assert_eq!(result.status, StatusCode::OK);
        assert!(format!("{result:?}").contains("StreamResultResponse"));
        let body: Vec<Bytes> = result
            .into_stream()
            .map(|chunk| chunk.unwrap())
            .collect()
            .await;
        assert_eq!(body.concat(), b"{\"Results\":[]}");

        let mut missing = StreamCommand::new("streams/docs?");
        missing.set_response_raw(None).await.unwrap();
        assert!(missing.into_result().is_none());
    }
}
