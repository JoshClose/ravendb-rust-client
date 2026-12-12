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
pub(crate) mod cluster_transaction;
mod doc;
mod document;
mod document_info;
mod document_session;
mod documents_changes;
mod entity_to_json;
pub(crate) mod events;
mod external_loaded;
pub(crate) mod in_memory_document_session_operations;
mod include_builder;
mod includes_util;
mod lazy;
mod loaders;
mod metadata;
pub(crate) mod operations;
mod response_time_information;
mod session_attachments;
pub(crate) mod session_counters;
mod session_info;
mod session_options;
mod session_patch;
pub(crate) mod session_revisions;
pub(crate) mod session_time_series;
mod stream;
mod stream_query_statistics;
mod tracked_entities;
mod tracked_entities_holder;

pub use advanced::{AdvancedSessionOperations, ConditionalLoadResult};
pub use cluster_transaction::{
    ClusterTransactionOperations, CompareExchangeSessionValue, CompareExchangeValuesStartingWith,
    LazyClusterTransactionOperations,
};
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
pub use include_builder::IncludeBuilder;
pub use lazy::{
    EagerSessionOperations, Lazy, LazyLoadStartingWithBuilder, LazyMultiLoaderWithInclude,
    LazySessionOperations,
};
pub use loaders::{LoadBuilder, LoadManyBuilder, LoadStartingWithBuilder, MultiLoaderWithInclude};
pub use metadata::MetadataDictionary;
pub use response_time_information::{ResponseTimeInformation, ResponseTimeItem};
pub use session_attachments::AttachmentsSessionOperations;
pub use session_counters::SessionDocumentCounters;
pub use session_info::SessionInfo;
pub use session_options::{
    ForceRevisionStrategy, OptimisticConcurrencyMode, SessionOptions, ShardedBatchBehavior,
    TransactionMode,
};
pub use session_patch::{JavaScriptArray, JavaScriptDictionary};
pub use session_revisions::{
    LazyRevisionsOperations, RevisionsForBuilder, RevisionsMetadataForBuilder,
    RevisionsSessionOperations,
};
pub use session_time_series::{
    SessionDocumentIncrementalTimeSeries, SessionDocumentRollupTypedTimeSeries,
    SessionDocumentTimeSeries, SessionDocumentTypedIncrementalTimeSeries,
    SessionDocumentTypedTimeSeries, TimeSeriesGetBuilder,
};
pub use stream::{
    LoadStartingWithIntoStreamBuilder, StreamIntoBuilder, StreamQueryBuilder, StreamResults,
    StreamStartsWithBuilder,
};
pub use stream_query_statistics::StreamQueryStatistics;
pub use tracked_entities::EntityInfo;
