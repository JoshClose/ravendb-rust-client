//! Port of `Raven.Client/Documents/Commands/MultiGet/GetResponse.cs`.

use crate::constants::headers;
use crate::exceptions::{Error, Result};
use http::StatusCode;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use std::time::Duration;

/// Port of `GetResponse`: the answer to one [`GetRequest`](super::GetRequest) of a
/// [`MultiGetCommand`](super::MultiGetCommand).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct GetResponse {
    /// Port of `Result`: the response body (`None` for `null`, a 404 or an empty 304).
    pub result: Option<Box<RawValue>>,
    /// Port of `Headers`. Names compare ignoring case; read them with
    /// [`header`](Self::header).
    pub headers: Vec<(String, String)>,
    /// Port of `StatusCode`. Responses answered from the HTTP cache report
    /// `304 Not Modified`, as C# does.
    pub status_code: StatusCode,
    /// Port of `ForceRetry`: the request must be sent again.
    pub force_retry: bool,
    /// Port of the internal `Elapsed`: the client-side time until the response was read.
    pub(crate) elapsed: Duration,
}

impl Default for GetResponse {
    fn default() -> Self {
        Self {
            result: None,
            headers: Vec::new(),
            status_code: StatusCode::OK,
            force_retry: false,
            elapsed: Duration::ZERO,
        }
    }
}

impl GetResponse {
    /// A response with this status and body, as the server or the cache gave it.
    pub fn new(status_code: StatusCode, result: Option<Box<RawValue>>) -> Self {
        Self {
            status_code,
            result,
            ..Self::default()
        }
    }

    /// The value of a header (the name compares ignoring case).
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(key, _)| key.eq_ignore_ascii_case(name))
            .map(|(_, value)| value.as_str())
    }

    /// Port of `GetEtagHeader`: the `ETag` header without its quotes.
    pub fn etag_header(&self) -> Option<String> {
        let value = self.header(headers::ETAG)?;
        Some(match value.strip_prefix('"') {
            Some(rest) => rest.strip_suffix('"').unwrap_or(rest).to_owned(),
            None => value.to_owned(),
        })
    }

    /// Port of `RequestHasErrors`: `false` for 200, 201, 203, 204, 304 and 404, `true`
    /// otherwise.
    pub fn request_has_errors(&self) -> bool {
        !matches!(
            self.status_code,
            StatusCode::OK
                | StatusCode::CREATED
                | StatusCode::NON_AUTHORITATIVE_INFORMATION
                | StatusCode::NO_CONTENT
                | StatusCode::NOT_MODIFIED
                | StatusCode::NOT_FOUND
        )
    }

    /// The body deserialized into `T` (`None` when there is no body).
    pub fn result_as<T: DeserializeOwned>(&self) -> Result<Option<T>> {
        match &self.result {
            None => Ok(None),
            Some(raw) => serde_json::from_str(raw.get())
                .map(Some)
                .map_err(|e| Error::deserialization(std::any::type_name::<T>(), e)),
        }
    }

    /// The client-side time until this response was read (C#'s internal `Elapsed`).
    pub fn elapsed(&self) -> Duration {
        self.elapsed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn errors_follow_csharp() {
        for status in [200, 201, 203, 204, 304, 404] {
            let response = GetResponse::new(StatusCode::from_u16(status).unwrap(), None);
            assert!(!response.request_has_errors(), "{status}");
        }
        for status in [400, 409, 500, 503] {
            let response = GetResponse::new(StatusCode::from_u16(status).unwrap(), None);
            assert!(response.request_has_errors(), "{status}");
        }
    }

    #[test]
    fn reads_headers_ignoring_case_and_strips_etag_quotes() {
        let mut response = GetResponse::default();
        response
            .headers
            .push(("etag".to_owned(), "\"A:1-x\"".to_owned()));
        assert_eq!(response.header("ETag"), Some("\"A:1-x\""));
        assert_eq!(response.etag_header().as_deref(), Some("A:1-x"));
        let raw = RawValue::from_string(r#"{"Results":[]}"#.to_owned()).unwrap();
        let response = GetResponse::new(StatusCode::OK, Some(raw));
        let value: serde_json::Value = response.result_as().unwrap().unwrap();
        assert!(value["Results"].is_array());
    }
}
