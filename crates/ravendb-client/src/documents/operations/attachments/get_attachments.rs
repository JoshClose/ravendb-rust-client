//! Port of `Raven.Client/Documents/Operations/Attachments/GetAttachmentsOperation.cs`,
//! `AttachmentEnumeratorResult.cs` and `LimitedStream.cs`.
//!
//! The response is a JSON object listing the attachments found (`AttachmentsMetadata`),
//! followed by their contents back to back, `Size` bytes each. C# parses the object, then
//! hands out one `LimitedStream` per attachment over the rest of the response;
//! [`AttachmentsEnumerator`] reads the object the same way and returns each content in
//! turn, so `LimitedStream` has no public counterpart.

use super::{AttachmentDetails, AttachmentRequest};
use crate::documents::DocumentStore;
use crate::documents::attachments::AttachmentType;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, RequestBody, ResponseDisposeHandling,
    ResponseType, ServerNode,
};
use bytes::{Bytes, BytesMut};
use futures_util::stream::{self, BoxStream};
use futures_util::{Stream, StreamExt};
use serde::{Deserialize, Serialize};
use std::fmt;
use std::sync::{Mutex, PoisonError};

/// Reads several attachments in one request. Attachments that don't exist are left out of
/// the result.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::attachments::{
///     AttachmentRequest, GetAttachmentsOperation,
/// };
///
/// let mut attachments = store
///     .operations()
///     .send(GetAttachmentsOperation::new([
///         AttachmentRequest::new("users/1", "photo.png")?,
///         AttachmentRequest::new("users/2", "photo.png")?,
///     ]))
///     .await?;
/// while let Some(attachment) = attachments.next().await? {
///     println!("{}: {} bytes", attachment.details.document_id, attachment.content.len());
/// }
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct GetAttachmentsOperation {
    attachments: Vec<AttachmentRequest>,
    attachment_type: AttachmentType,
}

impl GetAttachmentsOperation {
    /// Port of `GetAttachmentsOperation(attachments, AttachmentType.Document)`.
    pub fn new(attachments: impl IntoIterator<Item = AttachmentRequest>) -> Self {
        Self {
            attachments: attachments.into_iter().collect(),
            attachment_type: AttachmentType::Document,
        }
    }

    /// Port of the `type` argument.
    #[must_use]
    pub fn attachment_type(mut self, attachment_type: AttachmentType) -> Self {
        self.attachment_type = attachment_type;
        self
    }
}

impl Operation for GetAttachmentsOperation {
    type Command = GetAttachmentsCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<GetAttachmentsCommand> {
        Ok(GetAttachmentsCommand::new(
            self.attachments.clone(),
            self.attachment_type.clone(),
        ))
    }
}

/// `POST /databases/{db}/attachments/bulk` (C#'s internal
/// `GetAttachmentsOperation.GetAttachmentsCommand`).
#[derive(Debug)]
pub struct GetAttachmentsCommand {
    attachments: Vec<AttachmentRequest>,
    attachment_type: AttachmentType,
    result: Option<AttachmentsEnumerator>,
}

impl GetAttachmentsCommand {
    /// Port of `GetAttachmentsCommand(conventions, context, attachments, type)`.
    pub fn new(attachments: Vec<AttachmentRequest>, attachment_type: AttachmentType) -> Self {
        Self {
            attachments,
            attachment_type,
            result: None,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct RequestJson<'a> {
    attachment_type: &'a AttachmentType,
    attachments: &'a [AttachmentRequest],
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ResponseJson {
    #[serde(default)]
    attachments_metadata: Vec<AttachmentDetails>,
}

impl RavenCommand for GetAttachmentsCommand {
    type Result = AttachmentsEnumerator;

    fn is_read_request(&self) -> bool {
        true
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::post(format!(
            "{}/databases/{}/attachments/bulk",
            node.url, node.database
        ))
        .with_body(RequestBody::json(&RequestJson {
            attachment_type: &self.attachment_type,
            attachments: &self.attachments,
        })?))
    }

    async fn process_response(
        &mut self,
        _cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        self.result = Some(AttachmentsEnumerator::read(response.into_stream()).await?);
        Ok(ResponseDisposeHandling::Manually)
    }

    /// The attachments read; empty if the request was not answered with content.
    fn into_result(self) -> AttachmentsEnumerator {
        self.result.unwrap_or_else(AttachmentsEnumerator::empty)
    }
}

/// Port of `AttachmentEnumeratorResult`: one attachment read with
/// [`GetAttachmentsOperation`].
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct AttachmentEnumeratorResult {
    /// The attachment's details.
    pub details: AttachmentDetails,
    /// The content.
    pub content: Bytes,
}

/// The attachments read with [`GetAttachmentsOperation`] (C#'s
/// `IEnumerator<AttachmentEnumeratorResult>`): their details, known up front, and their
/// contents, read from the response one at a time with [`next`](Self::next).
///
/// The response holds an HTTP connection until every content is read or the enumerator is
/// dropped. Each content is held in memory while it is returned; use
/// [`GetAttachmentOperation`](super::GetAttachmentOperation) to stream a single large
/// attachment.
pub struct AttachmentsEnumerator {
    attachments: Vec<AttachmentDetails>,
    next_index: usize,
    // A mutex only to make the enumerator `Sync`; it is only reached through `&mut self`
    // (`get_mut`), so it is never locked.
    body: Mutex<BoxStream<'static, Result<Bytes>>>,
    buffer: BytesMut,
}

impl AttachmentsEnumerator {
    fn empty() -> Self {
        Self {
            attachments: Vec::new(),
            next_index: 0,
            body: Mutex::new(stream::empty().boxed()),
            buffer: BytesMut::new(),
        }
    }

    /// Reads the leading JSON object of the response, keeping the bytes after it.
    async fn read(body: impl Stream<Item = Result<Bytes>> + Send + 'static) -> Result<Self> {
        let mut body = body.boxed();
        let mut buffer = BytesMut::new();
        loop {
            let parsed = {
                let mut values =
                    serde_json::Deserializer::from_slice(&buffer).into_iter::<ResponseJson>();
                match values.next() {
                    Some(Ok(json)) => Some((json, values.byte_offset())),
                    // Nothing yet, or the object continues in the next chunk.
                    None => None,
                    Some(Err(e)) if e.is_eof() => None,
                    Some(Err(e)) => {
                        return Err(Error::deserialization("the attachments metadata", e));
                    }
                }
            };
            if let Some((json, end)) = parsed {
                let _ = buffer.split_to(end);
                return Ok(Self {
                    attachments: json.attachments_metadata,
                    next_index: 0,
                    body: Mutex::new(body),
                    buffer,
                });
            }
            match body.next().await {
                Some(chunk) => buffer.extend_from_slice(&chunk?),
                None => {
                    return Err(Error::InvalidData {
                        message: "could not read the attachments metadata: the response ended \
                                  before it did"
                            .to_owned(),
                        source: None,
                    });
                }
            }
        }
    }

    /// The details of every attachment found, in the order the contents arrive.
    pub fn attachments(&self) -> &[AttachmentDetails] {
        &self.attachments
    }

    /// Reads the next attachment's content; `None` after the last one.
    pub async fn next(&mut self) -> Result<Option<AttachmentEnumeratorResult>> {
        let Some(details) = self.attachments.get(self.next_index).cloned() else {
            return Ok(None);
        };
        match self.read_content(&details).await {
            Ok(content) => {
                self.next_index += 1;
                Ok(Some(AttachmentEnumeratorResult { details, content }))
            }
            Err(error) => {
                // The position in the response is lost: stop.
                self.next_index = self.attachments.len();
                Err(error)
            }
        }
    }

    async fn read_content(&mut self, details: &AttachmentDetails) -> Result<Bytes> {
        let size = usize::try_from(details.size).map_err(|_| Error::InvalidData {
            message: format!(
                "attachment '{}' of '{}' has an invalid size: {}",
                details.name, details.document_id, details.size
            ),
            source: None,
        })?;
        let body = self.body.get_mut().unwrap_or_else(PoisonError::into_inner);
        while self.buffer.len() < size {
            match body.next().await {
                Some(chunk) => self.buffer.extend_from_slice(&chunk?),
                None => {
                    return Err(Error::InvalidData {
                        message: format!(
                            "the response ended in the content of attachment '{}' of '{}' \
                             ({} of {size} bytes read)",
                            details.name,
                            details.document_id,
                            self.buffer.len()
                        ),
                        source: None,
                    });
                }
            }
        }
        Ok(self.buffer.split_to(size).freeze())
    }
}

impl fmt::Debug for AttachmentsEnumerator {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AttachmentsEnumerator")
            .field("attachments", &self.attachments)
            .field("next_index", &self.next_index)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::{HeaderMap, StatusCode};

    fn response_body() -> Vec<u8> {
        let mut body = br#"{"AttachmentsMetadata":[{"Name":"a}{\"","Hash":"h1","ContentType":"text/plain","Size":3,"ChangeVector":"A:1-x","DocumentId":"users/1"},{"Name":"empty","Hash":"h2","ContentType":"","Size":0,"ChangeVector":"A:2-x","DocumentId":"users/1"},{"Name":"b","Hash":"h3","ContentType":null,"Size":5,"ChangeVector":"A:3-x","DocumentId":"users/2"}]}"#.to_vec();
        // Contents that look like JSON, back to back.
        body.extend_from_slice(b"}]{");
        body.extend_from_slice(b"\x00 \"x\xff");
        body
    }

    fn split(body: &[u8], size: usize) -> impl Stream<Item = Result<Bytes>> + Send + 'static {
        let chunks: Vec<Result<Bytes>> = body
            .chunks(size)
            .map(|c| Ok(Bytes::copy_from_slice(c)))
            .collect();
        stream::iter(chunks)
    }

    async fn read_all(mut enumerator: AttachmentsEnumerator) -> Vec<(String, Vec<u8>)> {
        let mut all = Vec::new();
        while let Some(attachment) = enumerator.next().await.unwrap() {
            all.push((attachment.details.name, attachment.content.to_vec()));
        }
        assert!(enumerator.next().await.unwrap().is_none());
        all
    }

    #[tokio::test]
    async fn reads_metadata_then_contents_whatever_the_chunks() {
        let body = response_body();
        for size in [1, 2, 3, 7, 64, 255, 256, body.len()] {
            let enumerator = AttachmentsEnumerator::read(split(&body, size))
                .await
                .unwrap();
            assert_eq!(enumerator.attachments().len(), 3, "chunks of {size}");
            assert_eq!(enumerator.attachments()[0].name, "a}{\"");
            assert_eq!(enumerator.attachments()[2].content_type, None);
            assert_eq!(
                read_all(enumerator).await,
                vec![
                    ("a}{\"".to_owned(), b"}]{".to_vec()),
                    ("empty".to_owned(), Vec::new()),
                    ("b".to_owned(), b"\x00 \"x\xff".to_vec()),
                ],
                "chunks of {size}"
            );
        }
    }

    #[tokio::test]
    async fn the_contents_can_be_left_unread() {
        let body = response_body();
        let mut enumerator = AttachmentsEnumerator::read(split(&body, 5)).await.unwrap();
        let first = enumerator.next().await.unwrap().unwrap();
        assert_eq!(first.details.document_id, "users/1");
        drop(enumerator);
    }

    #[tokio::test]
    async fn no_attachments() {
        let enumerator = AttachmentsEnumerator::read(split(br#"{"AttachmentsMetadata":[]}"#, 4))
            .await
            .unwrap();
        assert!(enumerator.attachments().is_empty());
        assert!(read_all(enumerator).await.is_empty());
        let enumerator = AttachmentsEnumerator::read(split(b"{}", 1)).await.unwrap();
        assert!(enumerator.attachments().is_empty());
    }

    #[tokio::test]
    async fn truncated_responses_fail() {
        let body = response_body();
        let error = AttachmentsEnumerator::read(split(&body[..20], 3))
            .await
            .unwrap_err();
        assert!(matches!(error, Error::InvalidData { .. }));

        let mut enumerator = AttachmentsEnumerator::read(split(&body[..body.len() - 1], 3))
            .await
            .unwrap();
        enumerator.next().await.unwrap().unwrap();
        enumerator.next().await.unwrap().unwrap();
        let error = enumerator.next().await.unwrap_err();
        assert!(matches!(error, Error::InvalidData { .. }));
        assert!(enumerator.next().await.unwrap().is_none());

        let error = AttachmentsEnumerator::read(split(b"[1,2]", 3))
            .await
            .unwrap_err();
        assert!(matches!(error, Error::InvalidData { .. }));
    }

    #[tokio::test]
    async fn the_command_reads_the_response() {
        let mut command = GetAttachmentsCommand::new(
            vec![AttachmentRequest::new("users/1", "a").unwrap()],
            AttachmentType::Document,
        );
        command
            .process_response(
                &HttpCache::new(1024),
                RavenResponse::from_bytes("u", StatusCode::OK, HeaderMap::new(), response_body()),
                "u",
            )
            .await
            .unwrap();
        assert_eq!(read_all(command.into_result()).await.len(), 3);

        let command = GetAttachmentsCommand::new(Vec::new(), AttachmentType::Document);
        assert!(command.into_result().attachments().is_empty());
    }

    #[test]
    fn is_send_and_sync() {
        fn check<T: Send + Sync>() {}
        check::<AttachmentsEnumerator>();
        check::<GetAttachmentsCommand>();
    }
}
