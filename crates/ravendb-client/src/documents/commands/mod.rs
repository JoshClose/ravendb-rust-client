//! Port of `Raven.Client.Documents.Commands`: raw document commands, run with
//! [`RequestExecutor::execute`](crate::http::RequestExecutor::execute).
//!
//! | C# | Rust |
//! |---|---|
//! | `GetDocumentsCommand`, `GetDocumentsResult` | [`GetDocumentsCommand`], [`GetDocumentsResult`] |
//! | `ConditionalGetDocumentsCommand`, `ConditionalGetResult` | [`ConditionalGetDocumentsCommand`], [`ConditionalGetResult`] |
//! | `HeadDocumentCommand` | [`HeadDocumentCommand`] |
//! | `HeadAttachmentCommand` | [`HeadAttachmentCommand`] |
//! | `PutDocumentCommand` | [`PutDocumentCommand`] |
//! | `DeleteDocumentCommand` | [`DeleteDocumentCommand`] |
//! | `NextIdentityForCommand`, `SeedIdentityForCommand` | [`NextIdentityForCommand`], [`SeedIdentityForCommand`] |
//! | `GetNextOperationIdCommand`, `KillOperationCommand` | [`GetNextOperationIdCommand`], [`KillOperationCommand`] |
//! | `GetConflictsCommand`, `GetConflictsResult` | [`GetConflictsCommand`], [`GetConflictsResult`] |
//! | `GetDocumentSizeCommand`, `DocumentSizeDetails`, `SizeDetails` | [`GetDocumentSizeCommand`], [`DocumentSizeDetails`] |
//! | `GetCollectionFieldsCommand`, `PreviewCollectionCommand` | [`GetCollectionFieldsCommand`], [`PreviewCollectionCommand`] |
//! | `GetNextServerOperationIdCommand` | [`GetNextServerOperationIdCommand`] |
//! | `GetRevisionsCommand`, `BlittableArrayResult` (`Raven.Client.Json`) | [`GetRevisionsCommand`], [`BlittableArrayResult`] |
//! | `GetRevisionsBinEntryCommand` | [`GetRevisionsBinEntryCommand`] |
//! | `DeleteRevisionsCommand` | [`DeleteRevisionsCommand`] |
//! | `RevertRevisionsByIdCommand` | [`RevertRevisionsByIdCommand`] |
//! | `StreamCommand`, `StreamResult`, `StreamResult<T>`, `TimeSeriesStreamResult<T>` | [`StreamCommand`], [`StreamResultResponse`], [`StreamResult`], [`TimeSeriesStreamResult`] |
//! | `QueryStreamCommand` | [`QueryStreamCommand`] |
//! | `QueryCommand`, `ExplainQueryCommand` | [`QueryCommand`], [`ExplainQueryCommand`] |
//! | `Batches.*` | [`batches`] |
//! | `CreateSubscriptionCommand`, `UpdateSubscriptionCommand`, `DeleteSubscriptionCommand`, `DropSubscriptionConnectionCommand`, `GetSubscriptionsCommand`, `GetSubscriptionStateCommand` | [`CreateSubscriptionCommand`], [`UpdateSubscriptionCommand`], [`DeleteSubscriptionCommand`], [`DropSubscriptionConnectionCommand`], [`GetSubscriptionsCommand`], [`GetSubscriptionStateCommand`] |
//! | `GetTcpInfoForRemoteTaskCommand`, `GetRemoteTaskTopologyCommand` (internal in C#) | [`GetTcpInfoForRemoteTaskCommand`], [`GetRemoteTaskTopologyCommand`] |
//!
//! `next_hilo.rs` and `hilo_return.rs` are the HiLo generator's commands.

pub mod batches;
mod conditional_get_documents;
mod create_subscription;
mod delete_document;
mod delete_revisions;
mod delete_subscription;
mod drop_subscription_connection;
mod explain_query;
#[cfg(test)]
mod fixture_tests;
mod get_collection_fields;
mod get_conflicts;
mod get_document_size;
mod get_documents;
mod get_next_operation_id;
mod get_next_server_operation_id;
mod get_remote_task_topology;
mod get_revisions;
mod get_revisions_bin_entry;
mod get_subscription_state;
mod get_subscriptions;
mod get_tcp_info_for_remote_task;
mod head_attachment;
mod head_document;
mod hilo_return;
mod kill_operation;
pub mod multi_get;
pub(crate) mod next_hilo;
mod next_identity_for;
mod preview_collection;
mod put_document;
mod query;
mod query_stream;
mod revert_revisions_by_id;
mod seed_identity_for;
mod stream;
mod update_subscription;

pub use conditional_get_documents::{ConditionalGetDocumentsCommand, ConditionalGetResult};
pub use create_subscription::CreateSubscriptionCommand;
pub use delete_document::DeleteDocumentCommand;
pub use delete_revisions::DeleteRevisionsCommand;
pub use delete_subscription::DeleteSubscriptionCommand;
pub use drop_subscription_connection::DropSubscriptionConnectionCommand;
pub use explain_query::{ExplainQueryCommand, ExplainQueryResult};
pub use get_collection_fields::GetCollectionFieldsCommand;
pub use get_conflicts::{Conflict, GetConflictsCommand, GetConflictsResult};
pub use get_document_size::{DocumentSizeDetails, GetDocumentSizeCommand};
pub use get_documents::{GetDocumentsCommand, GetDocumentsResult};
pub use get_next_operation_id::GetNextOperationIdCommand;
pub use get_next_server_operation_id::GetNextServerOperationIdCommand;
pub use get_remote_task_topology::GetRemoteTaskTopologyCommand;
pub use get_revisions::{BlittableArrayResult, GetRevisionsCommand};
pub use get_revisions_bin_entry::GetRevisionsBinEntryCommand;
pub use get_subscription_state::GetSubscriptionStateCommand;
pub use get_subscriptions::GetSubscriptionsCommand;
pub use get_tcp_info_for_remote_task::GetTcpInfoForRemoteTaskCommand;
pub use head_attachment::HeadAttachmentCommand;
pub use head_document::HeadDocumentCommand;
pub use hilo_return::HiLoReturnCommand;
pub use kill_operation::KillOperationCommand;
pub(crate) use kill_operation::KillServerOperationCommand;
pub use next_hilo::NextHiLoCommand;
pub use next_identity_for::NextIdentityForCommand;
pub use preview_collection::PreviewCollectionCommand;
pub use put_document::PutDocumentCommand;
pub use query::QueryCommand;
pub(crate) use query::append_tag;
pub use query_stream::QueryStreamCommand;
pub use revert_revisions_by_id::RevertRevisionsByIdCommand;
pub use seed_identity_for::SeedIdentityForCommand;
pub use stream::{StreamCommand, StreamResult, StreamResultResponse, TimeSeriesStreamResult};
pub use update_subscription::UpdateSubscriptionCommand;
