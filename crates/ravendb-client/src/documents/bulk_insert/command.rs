//! Port of `BulkInsertOperation.BulkInsertCommand` (`Raven.Client/Documents/BulkInsert/BulkInsertOperation.cs`):
//! the one long request that carries a bulk insert.

use crate::constants::headers;
use crate::exceptions::Result;
use crate::http::{RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode, StreamBody};
use std::time::Duration;

/// `POST /databases/{db}/bulk_insert?id={id}&skipOverwriteIfUnchanged={True|False}` with a
/// streamed body (C#'s `BulkInsertStreamExposerContent`), on the node that reserved the
/// operation id, with C#'s 12-hour timeout.
///
/// C# sets `TransferEncodingChunked`; hyper sends a body of unknown length chunked on
/// HTTP/1.1 by itself (and HTTP/2 has no chunked encoding), so the command doesn't set the
/// header. The server's answer has no body.
#[derive(Debug)]
pub(crate) struct BulkInsertCommand {
    id: i64,
    body: StreamBody,
    node_tag: Option<String>,
    skip_overwrite_if_unchanged: bool,
    content_encoding: Option<&'static str>,
}

impl BulkInsertCommand {
    /// Port of `BulkInsertCommand(id, stream, nodeTag, skipOverwriteIfUnchanged)`, plus the
    /// `Content-Encoding` C# puts on the stream content when the body is compressed.
    pub(crate) fn new(
        id: i64,
        body: StreamBody,
        node_tag: Option<String>,
        skip_overwrite_if_unchanged: bool,
        content_encoding: Option<&'static str>,
    ) -> Self {
        Self {
            id,
            body,
            node_tag,
            skip_overwrite_if_unchanged,
            content_encoding,
        }
    }
}

impl RavenCommand for BulkInsertCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // C# interpolates the bool, which prints `True` or `False`.
        let skip = if self.skip_overwrite_if_unchanged {
            "True"
        } else {
            "False"
        };
        let mut request = RavenRequest::post(format!(
            "{}/databases/{}/bulk_insert?id={}&skipOverwriteIfUnchanged={skip}",
            node.url, node.database, self.id
        ));
        if let Some(encoding) = self.content_encoding {
            request.add_header(headers::CONTENT_ENCODING, encoding)?;
        }
        request.body = Some(RequestBody::Stream(self.body.clone()));
        Ok(request)
    }

    fn into_result(self) {}

    /// The global maximum, as in C#: the request lasts as long as the bulk insert.
    fn timeout(&self) -> Option<Duration> {
        Some(Duration::from_secs(12 * 60 * 60))
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytes::Bytes;

    fn body() -> StreamBody {
        StreamBody::new(futures_util::stream::iter([Ok(Bytes::from_static(b"[]"))]))
    }

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let command = BulkInsertCommand::new(7, body(), Some("A".to_owned()), false, None);
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/bulk_insert?id=7&skipOverwriteIfUnchanged=False"
        );
        assert!(request.headers.get(headers::CONTENT_ENCODING).is_none());
        assert!(matches!(request.body, Some(RequestBody::Stream(_))));
        assert!(!command.is_read_request());
        assert_eq!(command.response_type(), ResponseType::Empty);
        assert_eq!(command.selected_node_tag(), Some("A"));
        assert_eq!(command.timeout(), Some(Duration::from_secs(43_200)));
    }

    #[test]
    fn compressed_bodies_name_their_encoding() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let command = BulkInsertCommand::new(1, body(), None, true, Some("zstd"));
        let request = command.create_request(&node).unwrap();
        assert!(request.url.ends_with("?id=1&skipOverwriteIfUnchanged=True"));
        assert_eq!(request.headers[headers::CONTENT_ENCODING], "zstd");
        assert_eq!(command.selected_node_tag(), None);
    }
}
