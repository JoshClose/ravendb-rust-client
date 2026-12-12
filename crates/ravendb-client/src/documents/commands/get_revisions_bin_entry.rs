//! Port of `Raven.Client/Documents/Commands/GetRevisionsBinEntryCommand.cs`.

use super::BlittableArrayResult;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};

/// `GET /databases/{db}/revisions/bin?…`: the revisions bin, the last revision of each
/// deleted document whose revisions were kept.
///
/// Page with [`new`](Self::new) (`start`, `page_size`) or with the
/// [`continuation_token`](BlittableArrayResult::continuation_token) of the previous page
/// ([`from_continuation_token`](Self::from_continuation_token)).
#[derive(Debug, Clone)]
pub struct GetRevisionsBinEntryCommand {
    start: i32,
    page_size: Option<i32>,
    continuation_token: Option<String>,
    result: Option<BlittableArrayResult>,
}

impl GetRevisionsBinEntryCommand {
    /// Port of `GetRevisionsBinEntryCommand(start, pageSize)`.
    pub fn new(start: i32, page_size: Option<i32>) -> Self {
        Self {
            start,
            page_size,
            continuation_token: None,
            result: None,
        }
    }

    /// Port of `GetRevisionsBinEntryCommand(continuationToken)`: the page after the one that
    /// returned this token. The token is sent as the server gave it, unescaped, as in C#.
    pub fn from_continuation_token(continuation_token: impl Into<String>) -> Self {
        Self {
            start: 0,
            page_size: None,
            continuation_token: Some(continuation_token.into()),
            result: None,
        }
    }
}

impl RavenCommand for GetRevisionsBinEntryCommand {
    type Result = BlittableArrayResult;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/revisions/bin?&start={}",
            node.url, node.database, self.start
        );
        if let Some(page_size) = self.page_size {
            url.push_str(&format!("&pageSize={page_size}"));
        }
        if let Some(token) = self.continuation_token.as_deref().filter(|t| !t.is_empty()) {
            url.push_str("&continuationToken=");
            url.push_str(token);
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        // C# throws a bare InvalidOperationException on a missing body.
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(BlittableArrayResult::parse(
            response,
            "the revisions bin entries",
        )?);
        Ok(())
    }

    fn into_result(self) -> BlittableArrayResult {
        take_result(self.result, "GetRevisionsBinEntryCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_entries_and_rejects_a_missing_body() {
        let mut command = GetRevisionsBinEntryCommand::new(0, Some(20));
        command
            .set_response(
                Some(
                    br#"{"Results":[{"@metadata":{"@id":"users/1"}}],"ContinuationToken":"t","Extra":1}"#,
                ),
                false,
            )
            .unwrap();
        let result = command.into_result();
        assert_eq!(result.results[0]["@metadata"]["@id"], "users/1");
        assert_eq!(result.continuation_token.as_deref(), Some("t"));
        assert_eq!(result.total_results, 0);

        let mut command = GetRevisionsBinEntryCommand::from_continuation_token("t");
        assert!(matches!(
            command.set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
        let url = GetRevisionsBinEntryCommand::from_continuation_token("")
            .create_request(&ServerNode::new("http://a", "db"))
            .unwrap()
            .url;
        assert_eq!(url, "http://a/databases/db/revisions/bin?&start=0");
    }
}
