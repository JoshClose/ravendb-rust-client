//! [`RavenRequest`] and [`RequestBody`]: what a command's `create_request` builds (C#'s
//! `HttpRequestMessage` plus the `url` out-parameter of `RavenCommand.CreateRequest`).

use crate::constants;
use crate::exceptions::{Error, Result};
use bytes::Bytes;
use futures_util::Stream;
use futures_util::stream::BoxStream;
use http::header::{HeaderName, HeaderValue};
use http::{HeaderMap, Method};
use serde::Serialize;
use std::fmt;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::task::{Context, Poll};
use tokio::io::{AsyncRead, ReadBuf};

/// An HTTP request built by a [`RavenCommand`](crate::http::RavenCommand) for one node.
///
/// The request executor adds its own headers (`Raven-Client-Version`, `Topology-Etag`,
/// `If-None-Match`, …), the `raft-request-id` and `nodeTag` query parameters, and compresses
/// [`RequestBody::Json`] bodies as the conventions say, as C#'s `RequestExecutor` does.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct RavenRequest {
    /// The HTTP method.
    pub method: Method,
    /// The absolute URL: the node URL, the path and the query string, built exactly as C#
    /// builds it (see [`url_encode`](crate::util::url_encode) and
    /// [`escape_data_string`](crate::util::escape_data_string)).
    pub url: String,
    /// Request headers set by the command.
    pub headers: HeaderMap,
    /// The body, if any.
    pub body: Option<RequestBody>,
}

/// The body of a [`RavenRequest`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum RequestBody {
    /// JSON (C#'s `BlittableJsonContent`). The request executor compresses it with the
    /// conventions' HTTP compression algorithm when `use_http_compression` is on.
    Json(Bytes),
    /// Raw bytes, sent as they are (attachments and other binary content).
    Bytes(Bytes),
    /// A body read from a stream while it is sent (C#'s `StreamContent`), such as an
    /// attachment uploaded from a file. A stream can be sent only once; see [`StreamBody`].
    Stream(StreamBody),
}

impl RequestBody {
    /// Serializes `value` to a [`RequestBody::Json`] body.
    pub fn json<T: Serialize + ?Sized>(value: &T) -> Result<Self> {
        serde_json::to_vec(value)
            .map(|bytes| RequestBody::Json(Bytes::from(bytes)))
            .map_err(|e| Error::serialization("the request body", e))
    }

    /// The uncompressed bytes of the body; empty for [`RequestBody::Stream`], whose content
    /// is only read while it is sent.
    pub fn as_bytes(&self) -> &Bytes {
        static EMPTY: Bytes = Bytes::new();
        match self {
            RequestBody::Json(bytes) | RequestBody::Bytes(bytes) => bytes,
            RequestBody::Stream(_) => &EMPTY,
        }
    }
}

type BodyStream = BoxStream<'static, io::Result<Bytes>>;

/// A streamed request body: the content is read from a [`Stream`] of chunks or an
/// [`AsyncRead`] while the request is sent, so it is never held in memory as a whole.
///
/// Unlike C#, which requires a seekable stream and rewinds it before each attempt, the
/// stream is read once. Clones share it: the first request that sends it takes it, and a
/// command that builds its request again (a retry on another node after a failure) sees
/// [`is_consumed`](Self::is_consumed) and should fail instead. Use
/// [`RequestBody::Bytes`] when the request must survive failover.
#[derive(Clone)]
pub struct StreamBody {
    stream: Arc<Mutex<Option<BodyStream>>>,
}

impl StreamBody {
    /// A body read from a stream of chunks.
    pub fn new<S>(stream: S) -> Self
    where
        S: Stream<Item = io::Result<Bytes>> + Send + 'static,
    {
        Self {
            stream: Arc::new(Mutex::new(Some(Box::pin(stream)))),
        }
    }

    /// A body read from `reader` in chunks of up to 64 KiB.
    pub fn from_reader<R>(reader: R) -> Self
    where
        R: AsyncRead + Send + 'static,
    {
        Self::new(reader_stream(reader))
    }

    /// Whether a request already took the stream.
    pub fn is_consumed(&self) -> bool {
        self.stream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_none()
    }

    /// Takes the stream for sending; `None` once it was taken.
    pub(crate) fn take(&self) -> Option<BodyStream> {
        self.stream
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    /// Whether `other` is a clone of this body, sharing its stream (C# compares the `Stream`
    /// references to refuse one stream given to two attachments).
    pub(crate) fn shares_stream_with(&self, other: &StreamBody) -> bool {
        Arc::ptr_eq(&self.stream, &other.stream)
    }
}

impl fmt::Debug for StreamBody {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StreamBody")
            .field("consumed", &self.is_consumed())
            .finish()
    }
}

/// Reads `reader` as a stream of chunks of up to 64 KiB, for bodies that wrap a reader's
/// content (multipart forms).
pub(crate) fn reader_stream<R>(reader: R) -> impl Stream<Item = io::Result<Bytes>> + Send + 'static
where
    R: AsyncRead + Send + 'static,
{
    ReaderStream {
        reader: Some(Box::pin(reader)),
        buffer: vec![0; 64 * 1024].into_boxed_slice(),
    }
}

/// Reads an [`AsyncRead`] as a stream of chunks.
struct ReaderStream<R> {
    reader: Option<Pin<Box<R>>>,
    buffer: Box<[u8]>,
}

impl<R: AsyncRead> Stream for ReaderStream<R> {
    type Item = io::Result<Bytes>;

    fn poll_next(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        let this = self.get_mut();
        let Some(reader) = this.reader.as_mut() else {
            return Poll::Ready(None);
        };
        let mut buffer = ReadBuf::new(&mut this.buffer);
        match reader.as_mut().poll_read(cx, &mut buffer) {
            Poll::Pending => Poll::Pending,
            Poll::Ready(Err(error)) => {
                this.reader = None;
                Poll::Ready(Some(Err(error)))
            }
            Poll::Ready(Ok(())) if buffer.filled().is_empty() => {
                this.reader = None;
                Poll::Ready(None)
            }
            Poll::Ready(Ok(())) => Poll::Ready(Some(Ok(Bytes::copy_from_slice(buffer.filled())))),
        }
    }
}

impl RavenRequest {
    /// A request with no headers and no body.
    pub fn new(method: Method, url: impl Into<String>) -> Self {
        Self {
            method,
            url: url.into(),
            headers: HeaderMap::new(),
            body: None,
        }
    }

    /// A `GET` request.
    pub fn get(url: impl Into<String>) -> Self {
        Self::new(Method::GET, url)
    }

    /// A `PUT` request.
    pub fn put(url: impl Into<String>) -> Self {
        Self::new(Method::PUT, url)
    }

    /// A `POST` request.
    pub fn post(url: impl Into<String>) -> Self {
        Self::new(Method::POST, url)
    }

    /// A `DELETE` request.
    pub fn delete(url: impl Into<String>) -> Self {
        Self::new(Method::DELETE, url)
    }

    /// A `HEAD` request.
    pub fn head(url: impl Into<String>) -> Self {
        Self::new(Method::HEAD, url)
    }

    /// Sets the body.
    pub fn with_body(mut self, body: RequestBody) -> Self {
        self.body = Some(body);
        self
    }

    /// Adds a header, as C#'s `Headers.TryAddWithoutValidation` does. Fails if the name or
    /// value isn't valid in HTTP (for example, a value with a line break).
    pub fn add_header(&mut self, name: &str, value: &str) -> Result<()> {
        let name = HeaderName::from_bytes(name.as_bytes()).map_err(|e| {
            Error::invalid_argument(format!("'{name}' is not a valid header name: {e}"))
        })?;
        let value = HeaderValue::from_str(value).map_err(|e| {
            Error::invalid_argument(format!(
                "'{value}' is not a valid value for header {name}: {e}"
            ))
        })?;
        self.headers.append(name, value);
        Ok(())
    }

    /// Port of `RavenCommand.AddChangeVectorIfNotNull`: sends the change vector as
    /// `If-Match: "<change vector>"`.
    pub fn add_change_vector_if_not_null(&mut self, change_vector: Option<&str>) -> Result<()> {
        match change_vector {
            Some(change_vector) => self.add_header(
                constants::headers::IF_MATCH,
                &format!("\"{change_vector}\""),
            ),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_requests_with_headers_and_json_bodies() {
        let mut request = RavenRequest::put("http://localhost:8080/databases/db/docs?id=a")
            .with_body(RequestBody::json(&serde_json::json!({"Name": "x"})).unwrap());
        request
            .add_change_vector_if_not_null(Some("A:1-abc"))
            .unwrap();
        request.add_change_vector_if_not_null(None).unwrap();
        assert_eq!(request.method, Method::PUT);
        assert_eq!(request.headers.get("If-Match").unwrap(), "\"A:1-abc\"");
        assert_eq!(request.headers.len(), 1);
        match &request.body {
            Some(RequestBody::Json(bytes)) => assert_eq!(&bytes[..], br#"{"Name":"x"}"#),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn stream_bodies_are_read_once() {
        use futures_util::TryStreamExt;

        let body = StreamBody::from_reader(&b"hello attachment"[..]);
        let copy = RequestBody::Stream(body.clone());
        assert!(copy.as_bytes().is_empty());
        assert!(!body.is_consumed());
        let stream = body.take().unwrap();
        assert!(body.is_consumed());
        assert!(body.take().is_none());
        assert!(format!("{copy:?}").contains("consumed: true"));
        let chunks: Vec<Bytes> = stream.try_collect().await.unwrap();
        assert_eq!(chunks.concat(), b"hello attachment");

        let body = StreamBody::new(futures_util::stream::iter([
            Ok(Bytes::from_static(b"a")),
            Ok(Bytes::from_static(b"b")),
        ]));
        let chunks: Vec<Bytes> = body.take().unwrap().try_collect().await.unwrap();
        assert_eq!(chunks.concat(), b"ab");

        // Clones share the stream; another body is another stream.
        assert!(body.shares_stream_with(&body.clone()));
        assert!(!body.shares_stream_with(&StreamBody::from_reader(&b""[..])));
    }

    #[test]
    fn rejects_invalid_header_values() {
        let mut request = RavenRequest::get("http://localhost");
        assert!(matches!(
            request.add_header("If-Match", "a\nb"),
            Err(Error::InvalidArgument { .. })
        ));
        assert!(matches!(
            request.add_header("bad header", "x"),
            Err(Error::InvalidArgument { .. })
        ));
    }
}
