//! Port of `Raven.Client/Documents/Commands/HeadDocumentCommand.cs`.

use crate::constants;
use crate::exceptions::{Error, Result};
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, ResponseDisposeHandling, ServerNode,
};
use crate::util::escape_data_string;
use http::StatusCode;

/// `HEAD /databases/{db}/docs?id=…`: checks whether a document exists and returns its change
/// vector without loading it. The result is `None` when the document doesn't exist.
///
/// As in C#, a change vector passed to [`new`](Self::new) is sent as `If-None-Match`. The
/// request executor handles the server's `304 Not Modified` before the command sees it, so
/// the result is `None` in that case too (C#'s `DocumentExists` never passes one).
#[derive(Debug, Clone)]
pub struct HeadDocumentCommand {
    id: String,
    change_vector: Option<String>,
    result: Option<String>,
}

impl HeadDocumentCommand {
    /// Port of `HeadDocumentCommand(id, changeVector)`.
    pub fn new(id: impl Into<String>, change_vector: Option<&str>) -> Self {
        Self {
            id: id.into(),
            change_vector: change_vector.map(str::to_owned),
            result: None,
        }
    }
}

impl RavenCommand for HeadDocumentCommand {
    type Result = Option<String>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut request = RavenRequest::head(format!(
            "{}/databases/{}/docs?id={}",
            node.url,
            node.database,
            escape_data_string(&self.id)
        ));
        if let Some(change_vector) = &self.change_vector {
            // C# adds it unquoted (TryAddWithoutValidation).
            request.add_header(constants::headers::IF_NONE_MATCH, change_vector)?;
        }
        Ok(request)
    }

    async fn process_response(
        &mut self,
        _cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        if response.status() == StatusCode::NOT_MODIFIED {
            self.result = self.change_vector.clone();
            return Ok(ResponseDisposeHandling::Automatic);
        }
        if response.status() == StatusCode::NOT_FOUND {
            self.result = None;
            return Ok(ResponseDisposeHandling::Automatic);
        }
        // Port of HttpExtensions.GetRequiredEtagHeader.
        let Some(change_vector) = response.etag_header() else {
            return Err(Error::invalid_operation(
                "Response didn't had an ETag header",
            ));
        };
        self.result = Some(change_vector);
        Ok(ResponseDisposeHandling::Automatic)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        if response.is_some() {
            return Err(Error::invalid_response());
        }
        self.result = None;
        Ok(())
    }

    fn into_result(self) -> Option<String> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderMap;

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let request = HeadDocumentCommand::new("users/1", Some("A:1-x"))
            .create_request(&node)
            .unwrap();
        assert_eq!(request.method, http::Method::HEAD);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?id=users%2F1"
        );
        assert_eq!(request.headers["If-None-Match"], "A:1-x");
        let request = HeadDocumentCommand::new("users/1 é", None)
            .create_request(&node)
            .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?id=users%2F1%20%C3%A9"
        );
        assert!(request.headers.is_empty());
    }

    #[tokio::test]
    async fn reads_the_change_vector_from_the_etag() {
        let cache = HttpCache::new(1024);
        let mut headers = HeaderMap::new();
        headers.insert("ETag", "\"A:3-abc\"".parse().unwrap());
        let mut command = HeadDocumentCommand::new("users/1", None);
        command
            .process_response(
                &cache,
                RavenResponse::from_bytes("u", StatusCode::OK, headers, ""),
                "u",
            )
            .await
            .unwrap();
        assert_eq!(command.into_result().as_deref(), Some("A:3-abc"));

        let mut command = HeadDocumentCommand::new("users/1", None);
        let error = command
            .process_response(
                &cache,
                RavenResponse::from_bytes("u", StatusCode::OK, HeaderMap::new(), ""),
                "u",
            )
            .await
            .unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));

        // What the request executor does for 404 and 304.
        let mut command = HeadDocumentCommand::new("users/1", Some("A:3-abc"));
        command.set_response(None, true).unwrap();
        assert_eq!(command.into_result(), None);
    }
}
