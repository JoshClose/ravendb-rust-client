//! Port of `Raven.Client/Documents/Commands/ConditionalGetDocumentsCommand.cs`
//! (`ConditionalGetDocumentsCommand` and `ConditionalGetResult`).

use crate::constants;
use crate::exceptions::{Error, Result};
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, ResponseDisposeHandling, ServerNode,
};
use crate::util::escape_data_string;
use http::StatusCode;
use serde::Deserialize;
use serde_json::Value;

/// Port of `ConditionalGetResult`.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ConditionalGetResult {
    /// The document, with its `@metadata`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<Value>,
    /// The `ETag` header of the response as the server sent it, quotes included (C# reads
    /// `response.Headers.ETag.Tag`).
    #[serde(skip)]
    pub change_vector: Option<String>,
}

/// `GET /databases/{db}/docs?id=…` with `If-None-Match`: loads a document only if its change
/// vector differs from the given one. The result is `None` when the document didn't change
/// (`304 Not Modified`) or doesn't exist (404).
#[derive(Debug, Clone)]
pub struct ConditionalGetDocumentsCommand {
    id: String,
    change_vector: String,
    result: Option<ConditionalGetResult>,
    status_code: Option<StatusCode>,
}

impl ConditionalGetDocumentsCommand {
    /// Port of `ConditionalGetDocumentsCommand(id, changeVector)`.
    pub fn new(id: impl Into<String>, change_vector: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            change_vector: change_vector.into(),
            result: None,
            status_code: None,
        }
    }

    /// Port of `StatusCode`: `304 Not Modified` when the document still has the change
    /// vector, `404 Not Found` when it doesn't exist, `200 OK` when it was loaded; `None`
    /// before the command ran.
    pub fn status_code(&self) -> Option<StatusCode> {
        self.status_code
    }
}

impl RavenCommand for ConditionalGetDocumentsCommand {
    type Result = Option<ConditionalGetResult>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut request = RavenRequest::get(format!(
            "{}/databases/{}/docs?id={}",
            node.url,
            node.database,
            escape_data_string(&self.id)
        ));
        request.add_header(
            constants::headers::IF_NONE_MATCH,
            &format!("\"{}\"", self.change_vector),
        )?;
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        // The executor passes the cached payload (or nothing) for a 304, and nothing for a
        // 404; process_response sets 200 itself.
        self.status_code = Some(if from_cache {
            StatusCode::NOT_MODIFIED
        } else if response.is_none() {
            StatusCode::NOT_FOUND
        } else {
            StatusCode::OK
        });
        self.result = match response {
            None => None,
            Some(body) => Some(
                serde_json::from_slice(body)
                    .map_err(|e| Error::deserialization("the conditional get result", e))?,
            ),
        };
        Ok(())
    }

    async fn process_response(
        &mut self,
        cache: &HttpCache,
        response: RavenResponse,
        url: &str,
    ) -> Result<ResponseDisposeHandling> {
        if response.status() == StatusCode::NOT_MODIFIED {
            self.status_code = Some(StatusCode::NOT_MODIFIED);
            return Ok(ResponseDisposeHandling::Automatic);
        }
        let status = response.status();
        let etag = response.header(constants::headers::ETAG).map(str::to_owned);
        // The base ProcessResponse for object responses.
        let change_vector = response.etag_header();
        let body = response.bytes().await?;
        if body.is_empty() {
            self.set_response(None, false)?;
            self.status_code = Some(status);
            return Ok(ResponseDisposeHandling::Automatic);
        }
        if self.can_cache()
            && let Some(change_vector) = change_vector
        {
            cache.set(url, &change_vector, body.clone());
        }
        self.set_response(Some(&body), false)?;
        self.status_code = Some(status);
        if let Some(result) = &mut self.result {
            result.change_vector = etag;
        }
        Ok(ResponseDisposeHandling::Automatic)
    }

    fn into_result(self) -> Option<ConditionalGetResult> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderMap;

    #[test]
    fn builds_the_request_like_csharp() {
        let request = ConditionalGetDocumentsCommand::new("users/1 é", "A:1-x")
            .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?id=users%2F1%20%C3%A9"
        );
        assert_eq!(request.headers["If-None-Match"], "\"A:1-x\"");
    }

    #[tokio::test]
    async fn reads_the_document_and_the_etag() {
        let cache = HttpCache::new(1024);
        let mut headers = HeaderMap::new();
        headers.insert("ETag", "\"A:2-abc\"".parse().unwrap());
        let mut command = ConditionalGetDocumentsCommand::new("users/1", "A:1-abc");
        command
            .process_response(
                &cache,
                RavenResponse::from_bytes(
                    "u",
                    StatusCode::OK,
                    headers,
                    r#"{"Results":[{"Name":"John","@metadata":{"@id":"users/1"}}]}"#,
                ),
                "u",
            )
            .await
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.results[0]["Name"], "John");
        assert_eq!(result.change_vector.as_deref(), Some("\"A:2-abc\""));

        let mut command = ConditionalGetDocumentsCommand::new("users/1", "A:1-abc");
        command
            .process_response(
                &cache,
                RavenResponse::from_bytes("u", StatusCode::NOT_MODIFIED, HeaderMap::new(), ""),
                "u",
            )
            .await
            .unwrap();
        assert_eq!(command.into_result(), None);
    }
}
