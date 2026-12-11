//! [`RavenResponse`]: the response a command processes (C#'s `HttpResponseMessage`).

use crate::constants;
use crate::exceptions::{Error, Result};
use bytes::Bytes;
use futures_util::{Stream, StreamExt, TryStreamExt, future::Either, stream};
use http::{HeaderMap, StatusCode};

/// An HTTP response from a RavenDB node. Its body is readable once, either whole with
/// [`bytes`](Self::bytes) or as a stream with [`into_stream`](Self::into_stream); both are
/// already decompressed.
#[derive(Debug)]
pub struct RavenResponse {
    url: String,
    inner: Inner,
}

#[derive(Debug)]
enum Inner {
    Http(reqwest::Response),
    Buffered {
        status: StatusCode,
        headers: HeaderMap,
        body: Bytes,
    },
}

impl RavenResponse {
    pub(crate) fn from_reqwest(url: String, response: reqwest::Response) -> Self {
        Self {
            url,
            inner: Inner::Http(response),
        }
    }

    /// A response whose body is already in memory, for tests and for commands that replay
    /// stored content.
    pub fn from_bytes(
        url: impl Into<String>,
        status: StatusCode,
        headers: HeaderMap,
        body: impl Into<Bytes>,
    ) -> Self {
        Self {
            url: url.into(),
            inner: Inner::Buffered {
                status,
                headers,
                body: body.into(),
            },
        }
    }

    /// The URL the request was sent to.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The HTTP status.
    pub fn status(&self) -> StatusCode {
        match &self.inner {
            Inner::Http(response) => response.status(),
            Inner::Buffered { status, .. } => *status,
        }
    }

    /// The response headers. Compression headers (`Content-Encoding`, `Content-Length`) are
    /// removed when the body was decompressed.
    pub fn headers(&self) -> &HeaderMap {
        match &self.inner {
            Inner::Http(response) => response.headers(),
            Inner::Buffered { headers, .. } => headers,
        }
    }

    /// Reads the whole (decompressed) body.
    pub async fn bytes(self) -> Result<Bytes> {
        match self.inner {
            Inner::Http(response) => response.bytes().await.map_err(|e| transport(&self.url, e)),
            Inner::Buffered { body, .. } => Ok(body),
        }
    }

    /// The (decompressed) body as a stream of chunks, for commands with
    /// [`ResponseType::Raw`](crate::http::ResponseType::Raw).
    pub fn into_stream(self) -> impl Stream<Item = Result<Bytes>> + Send + 'static {
        let url = self.url;
        match self.inner {
            Inner::Http(response) => {
                Either::Left(response.bytes_stream().map_err(move |e| transport(&url, e)))
            }
            Inner::Buffered { body, .. } => {
                Either::Right(stream::once(async move { Ok(body) }).boxed())
            }
        }
    }

    /// Port of `HttpExtensions.GetEtagHeader`: the `ETag` header without its quotes.
    pub fn etag_header(&self) -> Option<String> {
        let value = self
            .headers()
            .get(constants::headers::ETAG)?
            .to_str()
            .ok()?;
        Some(etag_header_to_change_vector(value))
    }

    /// Port of `HttpExtensions.GetBoolHeader`: `Some(true)` for `true` (any case),
    /// `Some(false)` for any other value, `None` when the header is missing.
    pub fn bool_header(&self, name: &str) -> Option<bool> {
        let value = self.headers().get(name)?.to_str().ok()?;
        Some(value.trim().eq_ignore_ascii_case("true"))
    }

    /// The first value of a header, if it is valid text.
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers().get(name)?.to_str().ok()
    }
}

/// Port of `HttpExtensions.EtagHeaderToChangeVector`.
fn etag_header_to_change_vector(value: &str) -> String {
    match value.strip_prefix('"') {
        Some(rest) => rest.strip_suffix('"').unwrap_or(rest).to_owned(),
        None => value.to_owned(),
    }
}

pub(crate) fn transport(url: &str, error: reqwest::Error) -> Error {
    let mut message = format!("An exception occurred while contacting {url}: {error}");
    let mut source = std::error::Error::source(&error);
    while let Some(inner) = source {
        message.push_str(&format!(": {inner}"));
        source = inner.source();
    }
    Error::Transport {
        url: url.to_owned(),
        message,
        source: Box::new(error),
    }
}

/// The name .NET gives a status code (`HttpStatusCode.ToString()`), as C# writes it in error
/// messages: `ServiceUnavailable`, `NotFound`, …
pub fn status_code_name(status: StatusCode) -> String {
    let name = match status.as_u16() {
        400 => "BadRequest",
        401 => "Unauthorized",
        402 => "PaymentRequired",
        403 => "Forbidden",
        404 => "NotFound",
        405 => "MethodNotAllowed",
        406 => "NotAcceptable",
        407 => "ProxyAuthenticationRequired",
        408 => "RequestTimeout",
        409 => "Conflict",
        410 => "Gone",
        411 => "LengthRequired",
        412 => "PreconditionFailed",
        413 => "RequestEntityTooLarge",
        414 => "RequestUriTooLong",
        415 => "UnsupportedMediaType",
        416 => "RequestedRangeNotSatisfiable",
        417 => "ExpectationFailed",
        421 => "MisdirectedRequest",
        422 => "UnprocessableEntity",
        423 => "Locked",
        424 => "FailedDependency",
        426 => "UpgradeRequired",
        428 => "PreconditionRequired",
        429 => "TooManyRequests",
        431 => "RequestHeaderFieldsTooLarge",
        451 => "UnavailableForLegalReasons",
        500 => "InternalServerError",
        501 => "NotImplemented",
        502 => "BadGateway",
        503 => "ServiceUnavailable",
        504 => "GatewayTimeout",
        505 => "HttpVersionNotSupported",
        506 => "VariantAlsoNegotiates",
        507 => "InsufficientStorage",
        508 => "LoopDetected",
        510 => "NotExtended",
        511 => "NetworkAuthenticationRequired",
        200 => "OK",
        201 => "Created",
        202 => "Accepted",
        204 => "NoContent",
        304 => "NotModified",
        other => return other.to_string(),
    };
    name.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::TryStreamExt;

    fn response(headers: &[(&'static str, &'static str)]) -> RavenResponse {
        let mut map = HeaderMap::new();
        for (name, value) in headers {
            map.insert(*name, value.parse().unwrap());
        }
        RavenResponse::from_bytes("http://a/x", StatusCode::OK, map, "body")
    }

    #[test]
    fn reads_etag_and_bool_headers_like_csharp() {
        let r = response(&[("ETag", "\"A:1-abc\""), ("Refresh-Topology", "True")]);
        assert_eq!(r.etag_header().as_deref(), Some("A:1-abc"));
        assert_eq!(r.bool_header("Refresh-Topology"), Some(true));
        assert_eq!(r.bool_header("Refresh-Client-Configuration"), None);
        let r = response(&[("ETag", "12"), ("Refresh-Topology", "false")]);
        assert_eq!(r.etag_header().as_deref(), Some("12"));
        assert_eq!(r.bool_header("Refresh-Topology"), Some(false));
        assert_eq!(response(&[]).etag_header(), None);
    }

    #[tokio::test]
    async fn buffered_bodies_read_as_bytes_or_stream() {
        assert_eq!(&response(&[]).bytes().await.unwrap()[..], b"body");
        let chunks: Vec<Bytes> = response(&[]).into_stream().try_collect().await.unwrap();
        assert_eq!(chunks, vec![Bytes::from_static(b"body")]);
    }

    #[test]
    fn names_status_codes_like_dotnet() {
        assert_eq!(
            status_code_name(StatusCode::SERVICE_UNAVAILABLE),
            "ServiceUnavailable"
        );
        assert_eq!(status_code_name(StatusCode::NOT_FOUND), "NotFound");
        assert_eq!(status_code_name(StatusCode::from_u16(599).unwrap()), "599");
    }
}
