//! Port of `Raven.Client/Documents/Operations/Attachments/AttachmentDetails.cs`,
//! `AttachmentName.cs` and `AttachmentRequest.cs` (one file in RavenDB.Client 6.2).
//!
//! `AttachmentNameWithCount` is internal to C# (the server's replication and smuggler
//! formats) and is not ported.

use super::RemoteAttachmentParameters;
use crate::exceptions::{Error, Result};
use serde::{Deserialize, Serialize};

/// Port of `AttachmentName`: an attachment as listed in a document's `@attachments`
/// metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AttachmentName {
    /// The attachment's name, unique within its document.
    #[serde(default)]
    pub name: String,
    /// The Base64 hash of the content (the server stores identical content once).
    #[serde(default)]
    pub hash: String,
    /// The MIME type given when the attachment was stored; empty or `None` when none was.
    #[serde(default)]
    pub content_type: Option<String>,
    /// The size of the content in bytes.
    #[serde(default)]
    pub size: i64,
    /// Port of `RemoteParameters` (7.2): where and when the content is uploaded to remote
    /// storage; `None` for content stored in the database. Written only when set, as C#'s
    /// `ToJson` does.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_parameters: Option<RemoteAttachmentParameters>,
}

/// Port of `AttachmentDetails`: an attachment with the document it belongs to and its change
/// vector. Returned by the put, get and get-many operations.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AttachmentDetails {
    /// The attachment's name, unique within its document.
    #[serde(default)]
    pub name: String,
    /// The Base64 hash of the content (the server stores identical content once).
    #[serde(default)]
    pub hash: String,
    /// The MIME type given when the attachment was stored; empty or `None` when none was.
    #[serde(default)]
    pub content_type: Option<String>,
    /// The size of the content in bytes.
    #[serde(default)]
    pub size: i64,
    /// The change vector of the attachment.
    #[serde(default)]
    pub change_vector: String,
    /// The ID of the document the attachment belongs to.
    #[serde(default)]
    pub document_id: String,
    /// Port of `RemoteParameters` (7.2, from `AttachmentName`): where and when the content
    /// is uploaded to remote storage; `None` for content stored in the database.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remote_parameters: Option<RemoteAttachmentParameters>,
}

impl From<AttachmentDetails> for AttachmentName {
    fn from(details: AttachmentDetails) -> Self {
        AttachmentName {
            name: details.name,
            hash: details.hash,
            content_type: details.content_type,
            size: details.size,
            remote_parameters: details.remote_parameters,
        }
    }
}

/// Port of `AttachmentRequest`: one attachment to read with
/// [`GetAttachmentsOperation`](super::GetAttachmentsOperation).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "PascalCase")]
pub struct AttachmentRequest {
    document_id: String,
    name: String,
}

impl AttachmentRequest {
    /// Port of `AttachmentRequest(documentId, name)`. Fails with
    /// [`Error::InvalidArgument`] when either is empty or whitespace.
    pub fn new(document_id: impl Into<String>, name: impl Into<String>) -> Result<Self> {
        let document_id = document_id.into();
        let name = name.into();
        if is_blank(&document_id) {
            return Err(Error::invalid_argument(
                "documentId cannot be null or whitespace.",
            ));
        }
        if is_blank(&name) {
            return Err(Error::invalid_argument(
                "name cannot be null or whitespace.",
            ));
        }
        Ok(Self { document_id, name })
    }

    /// The ID of the document.
    pub fn document_id(&self) -> &str {
        &self.document_id
    }

    /// The name of the attachment.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// C#'s `string.IsNullOrWhiteSpace`.
pub(super) fn is_blank(value: &str) -> bool {
    value.trim().is_empty()
}

/// The `ArgumentNullException` C# throws for an empty or whitespace argument.
pub(super) fn require_not_blank(value: &str, parameter: &str) -> Result<()> {
    if is_blank(value) {
        return Err(Error::invalid_argument(format!(
            "Value cannot be null. (Parameter '{parameter}')"
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn details_read_the_server_json() {
        let details: AttachmentDetails = serde_json::from_str(
            r#"{"ChangeVector":"A:2-x","Name":"a.png","DocumentId":"users/1","ContentType":"image/png","Hash":"EcDnm3HDl2zNDALRMQ4lFsCO3J2Lb1fM1oDWOk2Octo=","Size":3,"Extra":1}"#,
        )
        .unwrap();
        assert_eq!(details.name, "a.png");
        assert_eq!(details.document_id, "users/1");
        assert_eq!(details.change_vector, "A:2-x");
        assert_eq!(details.content_type.as_deref(), Some("image/png"));
        assert_eq!(details.size, 3);
        assert_eq!(details.remote_parameters, None);
        let name = AttachmentName::from(details);
        assert_eq!(
            serde_json::to_value(&name).unwrap(),
            serde_json::json!({
                "Name": "a.png",
                "Hash": "EcDnm3HDl2zNDALRMQ4lFsCO3J2Lb1fM1oDWOk2Octo=",
                "ContentType": "image/png",
                "Size": 3
            })
        );
    }

    #[test]
    fn reads_remote_parameters() {
        let name: AttachmentName = serde_json::from_str(
            r#"{"Name":"a.png","Hash":"h","ContentType":"","Size":3,"RemoteParameters":{"At":"2026-01-02T03:04:05.0000000Z","Identifier":"S3","Flags":"Remote"}}"#,
        )
        .unwrap();
        let remote = name.remote_parameters.as_ref().unwrap();
        assert_eq!(remote.identifier, "S3");
        assert!(remote.is_remote_storage_attachment());
        // Written back as C#'s ToJson writes it.
        assert_eq!(
            serde_json::to_string(&name).unwrap(),
            r#"{"Name":"a.png","Hash":"h","ContentType":"","Size":3,"RemoteParameters":{"At":"2026-01-02T03:04:05.0000000Z","Identifier":"S3","Flags":"Remote"}}"#
        );
    }

    #[test]
    fn requests_need_a_document_id_and_a_name() {
        let request = AttachmentRequest::new("users/1", "a.txt").unwrap();
        assert_eq!(request.document_id(), "users/1");
        assert_eq!(request.name(), "a.txt");
        assert_eq!(
            serde_json::to_string(&request).unwrap(),
            r#"{"DocumentId":"users/1","Name":"a.txt"}"#
        );
        let error = AttachmentRequest::new(" ", "a.txt").unwrap_err();
        assert_eq!(
            error.to_string(),
            "documentId cannot be null or whitespace."
        );
        let error = AttachmentRequest::new("users/1", "").unwrap_err();
        assert_eq!(error.to_string(), "name cannot be null or whitespace.");
    }
}
