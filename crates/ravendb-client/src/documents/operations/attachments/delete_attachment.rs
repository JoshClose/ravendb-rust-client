//! Port of `Raven.Client/Documents/Operations/Attachments/DeleteAttachmentOperation.cs`.

use super::attachment_details::require_not_blank;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::Result;
use crate::http::{HttpCache, RavenCommand, RavenRequest, ResponseType, ServerNode};
use crate::util::escape_data_string;

/// Deletes an attachment of a document. Deleting an attachment that doesn't exist succeeds.
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::operations::attachments::DeleteAttachmentOperation;
///
/// store
///     .operations()
///     .send(DeleteAttachmentOperation::new("users/1", "photo.png"))
///     .await?;
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct DeleteAttachmentOperation {
    document_id: String,
    name: String,
    change_vector: Option<String>,
}

impl DeleteAttachmentOperation {
    /// Port of `DeleteAttachmentOperation(documentId, name)`.
    pub fn new(document_id: impl Into<String>, name: impl Into<String>) -> Self {
        Self {
            document_id: document_id.into(),
            name: name.into(),
            change_vector: None,
        }
    }

    /// Port of the `changeVector` argument: the delete fails with
    /// [`Error::Concurrency`](crate::Error::Concurrency) unless the attachment's current
    /// change vector matches.
    #[must_use]
    pub fn change_vector(mut self, change_vector: impl Into<String>) -> Self {
        self.change_vector = Some(change_vector.into());
        self
    }
}

impl Operation for DeleteAttachmentOperation {
    type Command = DeleteAttachmentCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<DeleteAttachmentCommand> {
        DeleteAttachmentCommand::new(
            self.document_id.clone(),
            self.name.clone(),
            self.change_vector.as_deref(),
        )
    }
}

/// `DELETE /databases/{db}/attachments?id=…&name=…` (C#'s internal
/// `DeleteAttachmentOperation.DeleteAttachmentCommand`).
#[derive(Debug, Clone)]
pub struct DeleteAttachmentCommand {
    document_id: String,
    name: String,
    change_vector: Option<String>,
}

impl DeleteAttachmentCommand {
    /// Port of `DeleteAttachmentCommand(documentId, name, changeVector)`. Fails with
    /// [`Error::InvalidArgument`](crate::Error::InvalidArgument) when the document ID or name
    /// is empty or whitespace.
    pub fn new(
        document_id: impl Into<String>,
        name: impl Into<String>,
        change_vector: Option<&str>,
    ) -> Result<Self> {
        let document_id = document_id.into();
        let name = name.into();
        require_not_blank(&document_id, "documentId")?;
        require_not_blank(&name, "name")?;
        Ok(Self {
            document_id,
            name,
            change_vector: change_vector.map(str::to_owned),
        })
    }
}

impl RavenCommand for DeleteAttachmentCommand {
    type Result = ();

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Empty
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut request = RavenRequest::delete(format!(
            "{}/databases/{}/attachments?id={}&name={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id),
            escape_data_string(&self.name)
        ));
        request.add_change_vector_if_not_null(self.change_vector.as_deref())?;
        Ok(request)
    }

    fn into_result(self) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exceptions::Error;

    #[test]
    fn rejects_blank_ids_and_names() {
        let error = DeleteAttachmentCommand::new("users/1", "\t", None).unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
        assert_eq!(
            error.to_string(),
            "Value cannot be null. (Parameter 'name')"
        );
        assert!(DeleteAttachmentCommand::new("", "a", None).is_err());
    }
}
