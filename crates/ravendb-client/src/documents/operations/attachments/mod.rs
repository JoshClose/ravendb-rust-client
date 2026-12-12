//! Port of `Raven.Client.Documents.Operations.Attachments`: store, read and delete the
//! attachments of documents and revisions without a session.
//!
//! | C# | Rust |
//! |---|---|
//! | `PutAttachmentOperation` | [`PutAttachmentOperation`], [`PutAttachmentCommand`], [`AttachmentContent`] |
//! | `GetAttachmentOperation` | [`GetAttachmentOperation`], [`GetAttachmentCommand`] |
//! | `AttachmentResult`, `AttachmentStream` | [`AttachmentResult`], [`AttachmentStream`] |
//! | `GetAttachmentsOperation`, `AttachmentEnumeratorResult` | [`GetAttachmentsOperation`], [`GetAttachmentsCommand`], [`AttachmentsEnumerator`], [`AttachmentEnumeratorResult`] |
//! | `LimitedStream` | internal to [`AttachmentsEnumerator`] |
//! | `DeleteAttachmentOperation` | [`DeleteAttachmentOperation`], [`DeleteAttachmentCommand`] |
//! | `AttachmentName`, `AttachmentDetails`, `AttachmentRequest` | [`AttachmentName`], [`AttachmentDetails`], [`AttachmentRequest`] |
//! | `RemoteAttachmentParameters` | [`RemoteAttachmentParameters`] |
//!
//! [`AttachmentType`](crate::documents::attachments::AttachmentType) is in
//! [`documents::attachments`](crate::documents::attachments) and
//! [`HeadAttachmentCommand`](crate::documents::commands::HeadAttachmentCommand) in
//! [`documents::commands`](crate::documents::commands), as in C#.
//!
//! Content read from the server is streamed: an [`AttachmentResult`] or an
//! [`AttachmentsEnumerator`] holds its HTTP connection until the content is read or the value
//! is dropped.

mod attachment_details;
mod attachment_stream;
mod delete_attachment;
#[cfg(test)]
mod fixture_tests;
mod get_attachment;
mod get_attachments;
mod put_attachment;
mod remote_attachment_parameters;

pub use attachment_details::{AttachmentDetails, AttachmentName, AttachmentRequest};
pub use attachment_stream::{AttachmentResult, AttachmentStream};
pub use delete_attachment::{DeleteAttachmentCommand, DeleteAttachmentOperation};
pub use get_attachment::{GetAttachmentCommand, GetAttachmentOperation};
pub use get_attachments::{
    AttachmentEnumeratorResult, AttachmentsEnumerator, GetAttachmentsCommand,
    GetAttachmentsOperation,
};
pub use put_attachment::{AttachmentContent, PutAttachmentCommand, PutAttachmentOperation};
pub use remote_attachment_parameters::RemoteAttachmentParameters;
