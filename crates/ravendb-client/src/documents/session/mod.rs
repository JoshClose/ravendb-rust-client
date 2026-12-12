//! Port of `Raven.Client.Documents.Session`: the session, a unit of work that tracks
//! entities and saves their changes in one batch (ADR-0001).
//!
//! Open one with [`DocumentStore::open_session`](crate::DocumentStore::open_session). Types
//! stored in a session implement [`Document`], usually with `#[derive(Document)]`; the
//! session hands out [`Doc<T>`] handles to the entities it tracks.
//!
//! What C# spreads over `InMemoryDocumentSessionOperations`, `AsyncDocumentSession` and
//! `IAsyncAdvancedSessionOperations` is [`DocumentSession`] (the everyday API) and
//! [`AdvancedSessionOperations`] (the session's state and advanced operations, from
//! [`DocumentSession::advanced`]). The sync `DocumentSession` twin is merged into the one
//! async API.

mod abstract_document_query;
mod advanced;
mod aggregation_document_query;
mod blittable_operation;
mod doc;
mod document;
mod document_info;
mod document_query;
mod document_query_customization;
mod document_query_more_like_this;
mod document_query_spatial;
mod document_session;
mod documents_changes;
mod entity_to_json;
pub(crate) mod events;
mod field_names;
mod group_by_document_query;
pub(crate) mod in_memory_document_session_operations;
mod includes_util;
mod loaders;
mod metadata;
mod method_call;
pub(crate) mod operations;
#[cfg(test)]
mod query_fixture_tests;
mod query_result_mode;
mod query_statistics;
pub mod querying;
mod raw_document_query;
mod session_info;
mod session_options;
mod session_query;
mod suggestion_document_query;
pub mod tokens;

pub use abstract_document_query::WhereParams;
pub use advanced::{AdvancedSessionOperations, ConditionalLoadResult};
pub use aggregation_document_query::AggregationDocumentQuery;
pub use doc::{Doc, DocMut, DocRef};
#[doc(hidden)]
pub use document::IdentityField;
pub use document::{Document, DocumentDescriptor};
pub use document_info::ConcurrencyCheckMode;
pub use document_query::{DocumentQuery, FilterFactory};
pub use document_query_customization::DocumentQueryCustomization;
pub use document_session::DocumentSession;
pub use documents_changes::{ChangeType, DocumentsChanges};
pub use events::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeStoreEvent, SessionCreatedEvent, SessionDisposingEvent,
};
pub use group_by_document_query::{GroupByDocumentQuery, GroupByField};
pub use loaders::{LoadBuilder, LoadManyBuilder, LoadStartingWithBuilder, MultiLoaderWithInclude};
pub use metadata::MetadataDictionary;
pub use method_call::{CmpXchg, MethodCall};
pub use query_result_mode::{Projected, QueryResultMode, Tracked};
pub use query_statistics::{OrderingType, QueryStatistics};
pub use raw_document_query::RawDocumentQuery;
pub use session_info::SessionInfo;
pub use session_options::{
    ForceRevisionStrategy, SessionOptions, ShardedBatchBehavior, TransactionMode,
};
pub use suggestion_document_query::SuggestionDocumentQuery;
