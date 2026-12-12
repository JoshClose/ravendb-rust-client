//! Port of `Raven.Client.Documents.Attachments`.
//!
//! | C# | Rust |
//! |---|---|
//! | `AttachmentType` | [`AttachmentType`] |
//! | `RemoteAttachmentFlags` | [`RemoteAttachmentFlags`] |
//! | `RemoteAttachmentsConfiguration`, `RemoteAttachmentsDestinationConfiguration` | [`RemoteAttachmentsConfiguration`], [`RemoteAttachmentsDestinationConfiguration`] |
//! | `RemoteAttachmentsS3Settings`, `RemoteAttachmentsAzureSettings` | [`RemoteAttachmentsS3Settings`], [`RemoteAttachmentsAzureSettings`] |
//!
//! `IRemoteAttachmentsSettings` (the folder name both settings have) is not ported. The
//! remote-attachments operations are in
//! [`operations::attachments::remote`](crate::documents::operations::attachments::remote).
//!
//! The operations that read and write attachments are in
//! [`operations::attachments`](crate::documents::operations::attachments).

mod remote_attachment_flags;
mod remote_attachments_configuration;

pub use remote_attachment_flags::RemoteAttachmentFlags;
pub use remote_attachments_configuration::{
    RemoteAttachmentsAzureSettings, RemoteAttachmentsConfiguration,
    RemoteAttachmentsDestinationConfiguration, RemoteAttachmentsS3Settings,
};

use serde::{Deserialize, Serialize};
use std::fmt;

/// Port of `AttachmentType`: whether an attachment is read from a document or from one of its
/// revisions.
///
/// Sent by name (`"Document"`, `"Revision"`), as C# writes `type.ToString()`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum AttachmentType {
    /// `Document`: the attachment of the current document.
    Document,
    /// `Revision`: the attachment as it was in a revision, found by the revision's change
    /// vector.
    Revision,
    /// A type this client version doesn't know.
    Unknown(String),
}

impl AttachmentType {
    /// The wire name.
    pub fn as_str(&self) -> &str {
        match self {
            AttachmentType::Document => "Document",
            AttachmentType::Revision => "Revision",
            AttachmentType::Unknown(value) => value,
        }
    }
}

impl From<String> for AttachmentType {
    fn from(value: String) -> Self {
        match value.as_str() {
            "Document" => AttachmentType::Document,
            "Revision" => AttachmentType::Revision,
            _ => AttachmentType::Unknown(value),
        }
    }
}

impl From<AttachmentType> for String {
    fn from(value: AttachmentType) -> Self {
        value.as_str().to_owned()
    }
}

impl fmt::Display for AttachmentType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn is_sent_by_name() {
        assert_eq!(
            serde_json::to_string(&AttachmentType::Revision).unwrap(),
            "\"Revision\""
        );
        assert_eq!(AttachmentType::Document.to_string(), "Document");
        let parsed: AttachmentType = serde_json::from_str("\"Document\"").unwrap();
        assert_eq!(parsed, AttachmentType::Document);
        let parsed: AttachmentType = serde_json::from_str("\"Remote\"").unwrap();
        assert_eq!(parsed, AttachmentType::Unknown("Remote".into()));
        assert_eq!(parsed.as_str(), "Remote");
    }
}
