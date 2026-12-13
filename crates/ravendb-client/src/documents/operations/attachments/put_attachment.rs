//! Port of `Raven.Client/Documents/Operations/Attachments/PutAttachmentOperation.cs`.

use super::attachment_details::require_not_blank;
use super::{AttachmentDetails, RemoteAttachmentParameters, StoreAttachmentParameters};
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ServerNode, StreamBody};
use crate::serde::format_date_time;
use crate::util::escape_data_string;
use bytes::{Bytes, BytesMut};

/// The content of an attachment to store: bytes in memory, or a [`StreamBody`] read while
/// the request is sent.
///
/// It is what [`PutAttachmentOperation`], a batch's
/// [`PutAttachmentCommandData`](crate::documents::commands::batches::PutAttachmentCommandData)
/// and the session's
/// [`attachments().store`](crate::documents::session::AttachmentsSessionOperations::store)
/// take.
///
/// Bytes can be sent again, so a put from bytes is retried on another node when the first
/// one fails, as C# retries with its seekable stream. A stream is read once: a put from a
/// stream fails instead of being retried (see [`PutAttachmentCommand`] and
/// [`SingleNodeBatchCommand`](crate::documents::commands::batches::SingleNodeBatchCommand)).
#[derive(Debug, Clone)]
#[non_exhaustive]
pub enum AttachmentContent {
    /// Content held in memory.
    Bytes(Bytes),
    /// Content read from a stream while it is sent.
    Stream(StreamBody),
}

impl AttachmentContent {
    /// Whether the content is a stream a request already took.
    pub(crate) fn is_consumed(&self) -> bool {
        matches!(self, AttachmentContent::Stream(stream) if stream.is_consumed())
    }
}

impl From<BytesMut> for AttachmentContent {
    fn from(value: BytesMut) -> Self {
        AttachmentContent::Bytes(value.freeze())
    }
}

impl From<Box<[u8]>> for AttachmentContent {
    fn from(value: Box<[u8]>) -> Self {
        AttachmentContent::Bytes(value.into())
    }
}

impl From<Bytes> for AttachmentContent {
    fn from(value: Bytes) -> Self {
        AttachmentContent::Bytes(value)
    }
}

impl From<Vec<u8>> for AttachmentContent {
    fn from(value: Vec<u8>) -> Self {
        AttachmentContent::Bytes(value.into())
    }
}

impl From<&'static [u8]> for AttachmentContent {
    fn from(value: &'static [u8]) -> Self {
        AttachmentContent::Bytes(Bytes::from_static(value))
    }
}

impl<const N: usize> From<&'static [u8; N]> for AttachmentContent {
    fn from(value: &'static [u8; N]) -> Self {
        AttachmentContent::Bytes(Bytes::from_static(value))
    }
}

impl From<String> for AttachmentContent {
    fn from(value: String) -> Self {
        AttachmentContent::Bytes(value.into())
    }
}

impl From<&'static str> for AttachmentContent {
    fn from(value: &'static str) -> Self {
        AttachmentContent::Bytes(Bytes::from_static(value.as_bytes()))
    }
}

impl From<StreamBody> for AttachmentContent {
    fn from(value: StreamBody) -> Self {
        AttachmentContent::Stream(value)
    }
}

/// Stores an attachment on a document, replacing an attachment of the same name. Returns the
/// stored attachment's [`AttachmentDetails`].
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::attachments::PutAttachmentOperation;
///
/// let details = store
///     .operations()
///     .send(PutAttachmentOperation::new("users/1", "photo.png", vec![1, 2, 3]).content_type("image/png"))
///     .await?;
/// assert_eq!(details.size, 3);
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct PutAttachmentOperation {
    document_id: String,
    name: String,
    content: AttachmentContent,
    content_type: Option<String>,
    change_vector: Option<String>,
    remote_parameters: Option<RemoteAttachmentParameters>,
}

impl PutAttachmentOperation {
    /// Port of `PutAttachmentOperation(documentId, name, stream)`. `content` is bytes
    /// (`Vec<u8>`, [`Bytes`], `&'static [u8]`, `String`) or a [`StreamBody`].
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<AttachmentContent>,
    ) -> Self {
        Self {
            document_id: document_id.into(),
            name: name.into(),
            content: content.into(),
            content_type: None,
            change_vector: None,
            remote_parameters: None,
        }
    }

    /// Port of `PutAttachmentOperation(documentId, parameters)` (7.2): the name, content and
    /// options from a [`StoreAttachmentParameters`].
    pub fn from_parameters(
        document_id: impl Into<String>,
        parameters: StoreAttachmentParameters,
    ) -> Self {
        Self {
            document_id: document_id.into(),
            name: parameters.name,
            content: parameters.content,
            content_type: parameters.content_type,
            change_vector: parameters.change_vector,
            remote_parameters: parameters.remote_parameters,
        }
    }

    /// Port of the `remoteParameters` argument (7.2): upload the content to the remote
    /// storage destination `parameters.identifier` names, at `parameters.at`. The database
    /// needs a remote-attachments configuration with that destination.
    #[must_use]
    pub fn remote_parameters(mut self, parameters: RemoteAttachmentParameters) -> Self {
        self.remote_parameters = Some(parameters);
        self
    }

    /// Port of the `contentType` argument: the MIME type stored with the attachment. A blank
    /// value is not sent, as in C#.
    #[must_use]
    pub fn content_type(mut self, content_type: impl Into<String>) -> Self {
        self.content_type = Some(content_type.into());
        self
    }

    /// Port of the `changeVector` argument: the put fails with
    /// [`Error::Concurrency`] unless the attachment's current change vector matches.
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }
}

impl Operation for PutAttachmentOperation {
    type Command = PutAttachmentCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<PutAttachmentCommand> {
        let command = PutAttachmentCommand::new(
            self.document_id.clone(),
            self.name.clone(),
            self.content.clone(),
            self.content_type.as_deref(),
            self.change_vector.as_deref(),
        )?;
        Ok(match &self.remote_parameters {
            Some(parameters) => command.with_remote_parameters(parameters.clone()),
            None => command,
        })
    }
}

/// `PUT /databases/{db}/attachments?id=…&name=…[&contentType=…]` (C#'s internal
/// `PutAttachmentOperation.PutAttachmentCommand`).
///
/// C# requires a seekable stream and rewinds it before each attempt. Content given as a
/// [`StreamBody`] is read once instead: building the request again after the stream was
/// sent (a retry on another node, or a second put with the same stream) fails with
/// [`Error::InvalidOperation`]. Use bytes when the put must survive failover.
#[derive(Debug, Clone)]
pub struct PutAttachmentCommand {
    document_id: String,
    name: String,
    content: AttachmentContent,
    content_type: Option<String>,
    change_vector: Option<String>,
    remote_parameters: Option<RemoteAttachmentParameters>,
    result: Option<AttachmentDetails>,
}

impl PutAttachmentCommand {
    /// Port of `PutAttachmentCommand(documentId, name, stream, contentType, changeVector)`.
    /// Fails with [`Error::InvalidArgument`] when the document ID or name is empty or
    /// whitespace, and with [`Error::InvalidOperation`] when a stream was already sent.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<AttachmentContent>,
        content_type: Option<&str>,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        let document_id = document_id.into();
        let name = name.into();
        require_not_blank(&document_id, "documentId")?;
        require_not_blank(&name, "name")?;
        let content = content.into();
        // Port of PutAttachmentCommandHelper.TryValidateStream (7.2; ValidateStream in 6.2).
        if content.is_consumed() {
            return Err(stream_was_already_used());
        }
        Ok(Self {
            document_id,
            name,
            content,
            content_type: content_type.map(str::to_owned),
            change_vector: change_vector.map(str::to_owned),
            remote_parameters: None,
            result: None,
        })
    }

    /// Port of the `remoteParameters` argument of C# 7.2's `PutAttachmentCommand`: sends
    /// `remoteAt` and `remoteIdentifier` with the request.
    #[must_use]
    pub fn with_remote_parameters(mut self, parameters: RemoteAttachmentParameters) -> Self {
        self.remote_parameters = Some(parameters);
        self
    }
}

/// Port of `PutAttachmentCommandHelper.ThrowStreamWasAlreadyUsed`, plus why it happens here.
pub(crate) fn stream_was_already_used() -> Error {
    Error::invalid_operation(
        "It is forbidden to re-use the same stream for more than one attachment. Use a unique \
         stream per put attachment command. A stream is sent only once, so a put from a stream \
         can't be retried on another node either; put the attachment from bytes when it must \
         survive a failover.",
    )
}

impl RavenCommand for PutAttachmentCommand {
    type Result = AttachmentDetails;

    fn is_read_request(&self) -> bool {
        false
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/attachments?id={}&name={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id),
            escape_data_string(&self.name)
        );
        if let Some(content_type) = &self.content_type
            && !content_type.trim().is_empty()
        {
            url.push_str("&contentType=");
            url.push_str(&escape_data_string(content_type));
        }
        if let Some(remote) = &self.remote_parameters {
            url.push_str("&remoteAt=");
            url.push_str(&escape_data_string(&format_date_time(&remote.at)));
            url.push_str("&remoteIdentifier=");
            url.push_str(&escape_data_string(&remote.identifier));
        }
        let body = match &self.content {
            AttachmentContent::Bytes(bytes) => RequestBody::Bytes(bytes.clone()),
            AttachmentContent::Stream(stream) => {
                // Port of PutAttachmentCommandHelper.PrepareStream: C# rewinds the stream;
                // a stream that was already sent can't be.
                if stream.is_consumed() {
                    return Err(stream_was_already_used());
                }
                RequestBody::Stream(stream.clone())
            }
        };
        let mut request = RavenRequest::put(url).with_body(body);
        request.add_change_vector_if_not_null(self.change_vector.as_deref())?;
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the attachment details", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> AttachmentDetails {
        take_result(self.result, "PutAttachmentCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::stream;

    fn node() -> ServerNode {
        ServerNode::new("http://127.0.0.1:8080", "db")
    }

    #[test]
    fn rejects_blank_ids_and_names() {
        let error = PutAttachmentCommand::new(" ", "a", b"abc", None, None).unwrap_err();
        assert_eq!(
            error.to_string(),
            "Value cannot be null. (Parameter 'documentId')"
        );
        let error = PutAttachmentCommand::new("users/1", "", b"abc", None, None).unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
    }

    #[test]
    fn bytes_are_sent_again_on_retry() {
        let command = PutAttachmentCommand::new("users/1", "a", vec![1, 2, 3], None, None).unwrap();
        for _ in 0..2 {
            let request = command.create_request(&node()).unwrap();
            assert!(matches!(request.body, Some(RequestBody::Bytes(ref b)) if b[..] == [1, 2, 3]));
        }
    }

    #[test]
    fn a_stream_is_sent_once() {
        let body = StreamBody::new(stream::iter([Ok(Bytes::from_static(b"abc"))]));
        let command = PutAttachmentCommand::new("users/1", "a", body.clone(), None, None).unwrap();
        let request = command.create_request(&node()).unwrap();
        let Some(RequestBody::Stream(sent)) = request.body else {
            panic!("a streamed body");
        };
        // What the request executor does when it sends the request.
        assert!(sent.take().is_some());

        let error = command.create_request(&node()).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(error.to_string().starts_with(
            "It is forbidden to re-use the same stream for more than one attachment."
        ));
        let error = PutAttachmentCommand::new("users/2", "a", body, None, None).unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
    }

    // Node.js PutAttachmentOperationRemoteTest.ts (MIT), "PutAttachmentCommand remote
    // parameters". Node's "leaves remoteAt out when upload time is not set" has no Rust
    // counterpart: RemoteAttachmentParameters always has a time.
    fn query(url: &str, name: &str) -> Option<String> {
        let query = url.split_once('?')?.1;
        query.split('&').find_map(|pair| {
            let (key, value) = pair.split_once('=')?;
            (key == name).then(|| crate::util::unescape_data_string(value))
        })
    }

    #[test]
    fn sends_remote_at_and_remote_identifier_in_the_url() {
        use chrono::{TimeZone, Utc};
        let at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let command = PutAttachmentCommand::new("users/1", "a.png", vec![1], None, None)
            .unwrap()
            .with_remote_parameters(RemoteAttachmentParameters::new("S3 Test&1", at).unwrap());
        let url = command.create_request(&node()).unwrap().url;
        assert_eq!(
            query(&url, "remoteAt").as_deref(),
            Some("2026-01-02T03:04:05.0000000Z")
        );
        assert_eq!(
            query(&url, "remoteIdentifier").as_deref(),
            Some("S3 Test&1")
        );

        let command = PutAttachmentCommand::new("users/1", "a.png", vec![1], None, None).unwrap();
        let url = command.create_request(&node()).unwrap().url;
        assert_eq!(query(&url, "remoteAt"), None);
        assert_eq!(query(&url, "remoteIdentifier"), None);
    }

    #[test]
    fn passes_store_attachment_parameters_to_the_command() {
        use crate::documents::operations::fixture_support::operation;
        use chrono::{TimeZone, Utc};
        let at = Utc.with_ymd_and_hms(2026, 1, 2, 3, 4, 5).unwrap();
        let command = operation(PutAttachmentOperation::from_parameters(
            "users/1",
            StoreAttachmentParameters::new("a.png", vec![1])
                .unwrap()
                .content_type("image/png")
                .remote_parameters(RemoteAttachmentParameters::new("S3", at).unwrap()),
        ));
        let url = command.create_request(&node()).unwrap().url;
        assert_eq!(query(&url, "name").as_deref(), Some("a.png"));
        assert_eq!(query(&url, "contentType").as_deref(), Some("image/png"));
        assert_eq!(
            query(&url, "remoteAt").as_deref(),
            Some("2026-01-02T03:04:05.0000000Z")
        );
        assert_eq!(query(&url, "remoteIdentifier").as_deref(), Some("S3"));
    }

    #[test]
    fn reads_the_details() {
        let mut command = PutAttachmentCommand::new("users/1", "a", "abc", None, None).unwrap();
        command
            .set_response(
                Some(br#"{"ChangeVector":"A:2-x","Name":"a","DocumentId":"users/1","ContentType":"","Hash":"h","Size":3}"#),
                false,
            )
            .unwrap();
        let details = command.into_result();
        assert_eq!(details.change_vector, "A:2-x");
        assert_eq!(details.content_type.as_deref(), Some(""));
        assert_eq!(details.size, 3);

        let mut command = PutAttachmentCommand::new("users/1", "a", "abc", None, None).unwrap();
        assert!(matches!(
            command.set_response(None, false),
            Err(Error::InvalidData { .. })
        ));
    }
}
