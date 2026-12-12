//! [`RavenRequest`] and [`RequestBody`]: what a command's `create_request` builds (C#'s
//! `HttpRequestMessage` plus the `url` out-parameter of `RavenCommand.CreateRequest`).

use crate::constants;
use crate::exceptions::{Error, Result};
use bytes::Bytes;
use http::header::{HeaderName, HeaderValue};
use http::{HeaderMap, Method};
use serde::Serialize;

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
}

impl RequestBody {
    /// Serializes `value` to a [`RequestBody::Json`] body.
    pub fn json<T: Serialize + ?Sized>(value: &T) -> Result<Self> {
        serde_json::to_vec(value)
            .map(|bytes| RequestBody::Json(Bytes::from(bytes)))
            .map_err(|e| Error::serialization("the request body", e))
    }

    /// The uncompressed bytes of the body.
    pub fn as_bytes(&self) -> &Bytes {
        match self {
            RequestBody::Json(bytes) | RequestBody::Bytes(bytes) => bytes,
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
