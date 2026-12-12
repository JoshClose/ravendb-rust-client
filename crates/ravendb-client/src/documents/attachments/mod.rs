//! Port of `Raven.Client.Documents.Attachments`.
//!
//! Only [`RemoteAttachmentFlags`] so far, which
//! [`RemoteAttachmentParameters`](crate::documents::operations::attachments::RemoteAttachmentParameters)
//! carries. The remote-attachments configuration (`RemoteAttachmentsConfiguration` and its
//! S3 and Azure settings) comes with its operations in Phase 4.

mod remote_attachment_flags;

pub use remote_attachment_flags::RemoteAttachmentFlags;
