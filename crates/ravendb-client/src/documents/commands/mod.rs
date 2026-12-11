//! Port of `Raven.Client.Documents.Commands`: raw document commands, run with
//! [`RequestExecutor::execute`](crate::http::RequestExecutor::execute).
//!
//! Owned by the raw-commands work (agent c), which adds the remaining commands
//! (`HeadDocumentCommand`, `GetRevisionsCommand`, `NextIdentityForCommand`, …) as one file
//! each. The exceptions are `next_hilo.rs` and `hilo_return.rs`, which belong to the identity
//! work (agent b).

pub mod batches;
mod delete_document;
mod get_documents;
mod hilo_return;
pub(crate) mod next_hilo;
mod put_document;

pub use delete_document::DeleteDocumentCommand;
pub use get_documents::{GetDocumentsCommand, GetDocumentsResult};
pub use hilo_return::HiLoReturnCommand;
pub use next_hilo::NextHiLoCommand;
pub use put_document::PutDocumentCommand;
