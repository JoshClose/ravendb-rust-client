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

mod advanced;
mod blittable_operation;
mod doc;
mod document;
mod document_info;
mod document_session;
mod documents_changes;
mod entity_to_json;
pub(crate) mod events;
mod external_loaded;
pub(crate) mod in_memory_document_session_operations;
mod includes_util;
mod loaders;
mod metadata;
pub(crate) mod operations;
mod session_info;
mod session_options;
mod stream;
mod stream_query_statistics;

pub use advanced::{AdvancedSessionOperations, ConditionalLoadResult};
pub use doc::{Doc, DocMut, DocRef};
#[doc(hidden)]
pub use document::IdentityField;
pub use document::{Document, DocumentDescriptor};
pub use document_info::ConcurrencyCheckMode;
pub use document_session::DocumentSession;
pub use documents_changes::{ChangeType, DocumentsChanges};
pub use events::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeStoreEvent, SessionCreatedEvent, SessionDisposingEvent,
};
pub use loaders::{LoadBuilder, LoadManyBuilder, LoadStartingWithBuilder, MultiLoaderWithInclude};
pub use metadata::MetadataDictionary;
pub use session_info::SessionInfo;
pub use session_options::{
    ForceRevisionStrategy, SessionOptions, ShardedBatchBehavior, TransactionMode,
};
pub use stream::{
    LoadStartingWithIntoStreamBuilder, StreamIntoBuilder, StreamQueryBuilder, StreamResults,
    StreamStartsWithBuilder,
};
pub use stream_query_statistics::StreamQueryStatistics;
