//! Port of `Raven.Client/ServerWide/Commands/GetRawStreamResultCommand.cs`.

use crate::exceptions::{Error, Result};
use crate::http::{
    RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseType, ServerNode,
};
use bytes::Bytes;
use http::Method;

/// Port of `GetRawStreamResultCommand`: sends a request to any server endpoint (`url` is
/// relative to the node, with or without a leading `/`) and returns the response body as it
/// is, read whole (C# copies it into a `MemoryStream`). The result is `None` for a response
/// without a body (`204 No Content`, or a 404, where C# fails with a
/// `NullReferenceException`).
///
/// ```
/// use ravendb_client::server_wide::commands::GetRawStreamResultCommand;
///
/// let command = GetRawStreamResultCommand::new("/admin/debug/info-package")?;
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct GetRawStreamResultCommand {
    command_url: String,
    method: Method,
    body: Option<Bytes>,
    result: Option<Bytes>,
}

impl GetRawStreamResultCommand {
    /// Port of `GetRawStreamResultCommand(commandUrl)`: a `GET`. Fails for a blank URL.
    pub fn new(command_url: impl Into<String>) -> Result<Self> {
        let command_url = command_url.into();
        if command_url.trim().is_empty() {
            return Err(Error::invalid_argument(
                "command path should not be empty (Parameter 'commandUrl')",
            ));
        }
        Ok(Self {
            command_url,
            method: Method::GET,
            body: None,
            result: None,
        })
    }

    /// Port of the `method` parameter (default `GET`).
    #[must_use]
    pub fn with_method(mut self, method: Method) -> Self {
        self.method = method;
        self
    }

    /// Port of the `headerStream` parameter: the request body, sent as it is.
    #[must_use]
    pub fn with_body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = Some(body.into());
        self
    }
}

impl RavenCommand for GetRawStreamResultCommand {
    type Result = Option<Bytes>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = if self.command_url.starts_with('/') {
            format!("{}{}", node.url, self.command_url)
        } else {
            format!("{}/{}", node.url, self.command_url)
        };
        let mut request = RavenRequest::new(self.method.clone(), url);
        request.body = self.body.clone().map(RequestBody::Bytes);
        Ok(request)
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        self.result = match response {
            Some(response) => Some(response.bytes().await?),
            None => None,
        };
        Ok(())
    }

    fn into_result(self) -> Option<Bytes> {
        self.result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderMap, StatusCode};

    #[test]
    fn builds_the_url_with_or_without_a_slash() {
        let node = ServerNode::new("http://a:8080", "db");
        let request = GetRawStreamResultCommand::new("/admin/debug")
            .unwrap()
            .create_request(&node)
            .unwrap();
        assert_eq!(request.url, "http://a:8080/admin/debug");
        assert_eq!(request.method, Method::GET);
        assert!(request.body.is_none());
        let request = GetRawStreamResultCommand::new("databases/db/debug")
            .unwrap()
            .with_method(Method::POST)
            .with_body(Bytes::from_static(b"{}"))
            .create_request(&node)
            .unwrap();
        assert_eq!(request.url, "http://a:8080/databases/db/debug");
        assert_eq!(request.method, Method::POST);
        assert!(matches!(request.body, Some(RequestBody::Bytes(ref b)) if b == "{}"));
        assert!(GetRawStreamResultCommand::new(" ").is_err());
    }

    #[tokio::test]
    async fn reads_the_whole_body() {
        let mut command = GetRawStreamResultCommand::new("x").unwrap();
        assert!(command.is_read_request());
        assert_eq!(command.response_type(), ResponseType::Raw);
        let response =
            RavenResponse::from_bytes("http://a/x", StatusCode::OK, HeaderMap::new(), "raw");
        command.set_response_raw(Some(response)).await.unwrap();
        assert_eq!(command.into_result().unwrap(), "raw");
        let mut missing = GetRawStreamResultCommand::new("x").unwrap();
        missing.set_response_raw(None).await.unwrap();
        assert!(missing.into_result().is_none());
    }
}
