//! Port of `Raven.Client/ServerWide/Commands/GetRawStreamResultCommand.cs`.

use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{
    RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseType, ServerNode,
};
use bytes::Bytes;
use http::Method;

/// Sends a request to any server path and returns the raw response body (C#'s
/// `GetRawStreamResultCommand`; the body is read into memory instead of a stream).
#[derive(Debug, Clone)]
pub struct GetRawStreamResultCommand {
    command_url: String,
    body: Option<Bytes>,
    method: Method,
    result: Option<Bytes>,
}

impl GetRawStreamResultCommand {
    /// Port of `GetRawStreamResultCommand(commandUrl)`: `GET {node}/{command_url}`. Fails if
    /// the path is blank.
    pub fn new(command_url: impl Into<String>) -> Result<Self> {
        let command_url = command_url.into();
        if command_url.trim().is_empty() {
            return Err(Error::invalid_argument(
                "command path should not be empty (Parameter 'commandUrl')",
            ));
        }
        Ok(Self {
            command_url,
            body: None,
            method: Method::GET,
            result: None,
        })
    }

    /// Port of the `headerStream` argument: the request body.
    #[must_use]
    pub fn body(mut self, body: impl Into<Bytes>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Port of the `method` argument (`GET` by default).
    #[must_use]
    pub fn method(mut self, method: Method) -> Self {
        self.method = method;
        self
    }
}

impl RavenCommand for GetRawStreamResultCommand {
    type Result = Bytes;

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
        if let Some(body) = &self.body {
            request = request.with_body(RequestBody::Bytes(body.clone()));
        }
        Ok(request)
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        self.result = Some(match response {
            Some(response) => response.bytes().await?,
            None => Bytes::new(),
        });
        Ok(())
    }

    fn into_result(self) -> Bytes {
        take_result(self.result, "GetRawStreamResultCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needs_a_path() {
        assert!(GetRawStreamResultCommand::new(" ").is_err());
    }
}
