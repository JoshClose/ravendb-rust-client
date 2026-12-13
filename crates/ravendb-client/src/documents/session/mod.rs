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
pub(crate) mod cluster_transaction;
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
mod external_loaded;
mod field_names;
mod group_by_document_query;
pub(crate) mod in_memory_document_session_operations;
mod include_builder;
mod includes_util;
mod lazy;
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
mod response_time_information;
mod session_attachments;
pub(crate) mod session_counters;
mod session_info;
mod session_options;
mod session_patch;
mod session_query;
pub(crate) mod session_revisions;
pub(crate) mod session_time_series;
mod stream;
mod stream_query_statistics;
mod suggestion_document_query;
pub mod tokens;
mod tracked_entities;
mod tracked_entities_holder;

pub use abstract_document_query::WhereParams;
pub use advanced::{AdvancedSessionOperations, ConditionalLoadResult};
pub use aggregation_document_query::AggregationDocumentQuery;
pub use cluster_transaction::{
    ClusterTransactionOperations, CompareExchangeSessionValue, CompareExchangeValuesStartingWith,
    LazyClusterTransactionOperations,
};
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
    BeforeQueryEvent, BeforeStoreEvent, SessionCreatedEvent, SessionDisposingEvent,
};
pub use group_by_document_query::{GroupByDocumentQuery, GroupByField};
pub use include_builder::IncludeBuilder;
pub use lazy::{
    EagerSessionOperations, Lazy, LazyLoadStartingWithBuilder, LazyMultiLoaderWithInclude,
    LazySessionOperations,
};
pub use loaders::{LoadBuilder, LoadManyBuilder, LoadStartingWithBuilder, MultiLoaderWithInclude};
pub use metadata::{MetadataDictionary, MetadataExt};
pub use method_call::{CmpXchg, MethodCall};
pub use query_result_mode::{Projected, QueryResultMode, Tracked};
pub use query_statistics::{NullsOrdering, OrderingType, QueryStatistics};
pub use raw_document_query::RawDocumentQuery;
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
    SessionDocumentTypedTimeSeries, TimeSeriesGetBuilder, TimeSeriesStreamBuilder,
};
pub use stream::{
    LoadStartingWithIntoStreamBuilder, StreamIntoBuilder, StreamQueryBuilder, StreamResults,
    StreamStartsWithBuilder, TimeSeriesEntryStream, TimeSeriesStreamResults,
};
pub use stream_query_statistics::StreamQueryStatistics;
pub use suggestion_document_query::SuggestionDocumentQuery;
pub use tracked_entities::EntityInfo;
