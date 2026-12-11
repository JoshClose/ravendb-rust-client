//! Port of `Raven.Client.Documents.Operations.Attachments`.
//!
//! Only [`RemoteAttachmentParameters`] so far, which
//! [`PutAttachmentCommandData`](crate::documents::commands::batches::PutAttachmentCommandData)
//! takes. The attachment operations come with the session's attachments in Phase 2.

mod remote_attachment_parameters;

pub use remote_attachment_parameters::RemoteAttachmentParameters;
