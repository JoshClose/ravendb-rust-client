//! Port of `Raven.Client.Documents.Operations.Attachments`: store, read and delete the
//! attachments of documents and revisions without a session.
//!
//! | C# | Rust |
//! |---|---|
//! | `PutAttachmentOperation` | [`PutAttachmentOperation`], [`PutAttachmentCommand`], [`AttachmentContent`] |
//! | `StoreAttachmentParameters`, `IStoreAttachmentParameters` (7.2) | [`StoreAttachmentParameters`] |
//! | `GetAttachmentOperation` | [`GetAttachmentOperation`], [`GetAttachmentCommand`] |
//! | `AttachmentResult`, `AttachmentStream` | [`AttachmentResult`], [`AttachmentStream`] |
//! | `GetAttachmentsOperation`, `AttachmentEnumeratorResult` | [`GetAttachmentsOperation`], [`GetAttachmentsCommand`], [`AttachmentsEnumerator`], [`AttachmentEnumeratorResult`] |
//! | `LimitedStream` | internal to [`AttachmentsEnumerator`] |
//! | `DeleteAttachmentOperation` | [`DeleteAttachmentOperation`], [`DeleteAttachmentCommand`] |
//! | `DeleteAttachmentsOperation` (7.2) | [`DeleteAttachmentsOperation`], [`DeleteAttachmentsCommand`] |
//! | `AttachmentName`, `AttachmentDetails`, `AttachmentRequest` | [`AttachmentName`], [`AttachmentDetails`], [`AttachmentRequest`] |
//! | `RemoteAttachmentParameters` | [`RemoteAttachmentParameters`] |
//! | `Remote.*` (7.2: configure where attachments are uploaded) | [`remote`] |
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
mod delete_attachments;
#[cfg(test)]
mod fixture_tests;
mod get_attachment;
mod get_attachments;
mod put_attachment;
pub mod remote;
mod remote_attachment_parameters;
mod store_attachment_parameters;

pub use attachment_details::{AttachmentDetails, AttachmentName, AttachmentRequest};
pub use attachment_stream::{AttachmentResult, AttachmentStream};
pub use delete_attachment::{DeleteAttachmentCommand, DeleteAttachmentOperation};
pub use delete_attachments::{DeleteAttachmentsCommand, DeleteAttachmentsOperation};
pub use get_attachment::{GetAttachmentCommand, GetAttachmentOperation};
pub use get_attachments::{
    AttachmentEnumeratorResult, AttachmentsEnumerator, GetAttachmentsCommand,
    GetAttachmentsOperation,
};
pub(crate) use put_attachment::stream_was_already_used;
pub use put_attachment::{AttachmentContent, PutAttachmentCommand, PutAttachmentOperation};
pub use remote_attachment_parameters::RemoteAttachmentParameters;
pub use store_attachment_parameters::StoreAttachmentParameters;
