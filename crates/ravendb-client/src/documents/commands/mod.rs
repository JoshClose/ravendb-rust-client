//! Port of `Raven.Client.Documents.Commands`: raw document commands, run with
//! [`RequestExecutor::execute`](crate::http::RequestExecutor::execute).
//!
//! Owned by the raw-commands work (agent c), which adds the remaining commands
//! (`HeadDocumentCommand`, `GetRevisionsCommand`, `NextIdentityForCommand`, …) as one file
//! each.

pub mod batches;
mod delete_document;
mod get_documents;
mod put_document;

pub use delete_document::DeleteDocumentCommand;
pub use get_documents::{GetDocumentsCommand, GetDocumentsResult};
pub use put_document::PutDocumentCommand;
