//! Port of `Raven.Client/Documents/Operations/Attachments/DeleteAttachmentsOperation.cs`.

use super::AttachmentRequest;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, RequestBody, ResponseType, ServerNode};
use serde::Serialize;

/// Deletes attachments of one or more documents in one request. An attachment that doesn't
/// exist is skipped.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::attachments::{
///     AttachmentRequest, DeleteAttachmentsOperation,
/// };
///
/// store
///     .operations()
///     .send(DeleteAttachmentsOperation::new([
///         AttachmentRequest::new("users/1", "photo.png")?,
///         AttachmentRequest::new("users/2", "cv.pdf")?,
///     ]))
///     .await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct DeleteAttachmentsOperation {
    attachments: Vec<AttachmentRequest>,
}

impl DeleteAttachmentsOperation {
    /// Port of `DeleteAttachmentsOperation(attachments)`.
    pub fn new(attachments: impl IntoIterator<Item = AttachmentRequest>) -> Self {
        Self {
            attachments: attachments.into_iter().collect(),
        }
    }
}

impl Operation for DeleteAttachmentsOperation {
    type Command = DeleteAttachmentsCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<DeleteAttachmentsCommand> {
        DeleteAttachmentsCommand::new(conventions, self.attachments.clone())
    }
}

/// `DELETE /databases/{db}/attachments/bulk` with the attachments in the body (C#'s internal
/// `DeleteAttachmentsOperation.DeleteAttachmentsCommand`).
#[derive(Debug, Clone)]
pub struct DeleteAttachmentsCommand {
    attachments: Vec<AttachmentRequest>,
    body: RequestBody,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Body<'a> {
    attachments: &'a [AttachmentRequest],
}

impl DeleteAttachmentsCommand {
    /// A command deleting `attachments`.
    pub fn new(
        _conventions: &DocumentConventions,
        attachments: impl IntoIterator<Item = AttachmentRequest>,
    ) -> Result<Self> {
        let attachments: Vec<AttachmentRequest> = attachments.into_iter().collect();
        let body = RequestBody::json(&Body {
            attachments: &attachments,
        })?;
        Ok(Self { attachments, body })
    }

    /// The attachments to delete.
    pub fn attachments(&self) -> &[AttachmentRequest] {
        &self.attachments
    }
}

impl RavenCommand for DeleteAttachmentsCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::delete(format!(
            "{}/databases/{}/attachments/bulk",
            node.url, node.database
        ))
        .with_body(self.body.clone()))
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::ServerNode;

    #[test]
    fn sends_the_list_and_expects_no_response() {
        let attachments = vec![AttachmentRequest::new("users/1", "a.txt").unwrap()];
        let command =
            DeleteAttachmentsCommand::new(&DocumentConventions::default(), attachments).unwrap();
        assert_eq!(command.attachments().len(), 1);
        assert!(!command.is_read_request());
        assert!(matches!(command.response_type(), ResponseType::Empty));
        let request = command
            .create_request(&ServerNode::new("http://127.0.0.1:8080", "db"))
            .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/attachments/bulk"
        );
    }
}
