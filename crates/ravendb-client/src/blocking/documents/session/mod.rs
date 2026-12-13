//! The blocking session: [`DocumentSession`], [`AdvancedSessionOperations`], the load and
//! query builders, lazy operations, attachments, counters, time series, revisions, cluster
//! transactions and streaming.
//!
//! The types the session uses without async methods ([`Doc`],
//! [`SessionOptions`](crate::documents::session::SessionOptions),
//! [`IncludeBuilder`](crate::documents::session::IncludeBuilder), query statistics, …) are
//! the async API's, from [`crate::documents::session`].

mod attachments;
mod cluster_transaction;
mod counters;
mod document_query;
mod lazy;
mod loaders;
mod raw_document_query;
mod revisions;
mod stream;
mod time_series;

pub use attachments::AttachmentsSessionOperations;
pub use cluster_transaction::{
    ClusterTransactionOperations, CompareExchangeValuesStartingWith,
    LazyClusterTransactionOperations,
};
pub use counters::SessionDocumentCounters;
pub use document_query::{
    AggregationDocumentQuery, DocumentQuery, GroupByDocumentQuery, SuggestionDocumentQuery,
};
pub use lazy::{
    EagerSessionOperations, Lazy, LazyLoadStartingWithBuilder, LazyMultiLoaderWithInclude,
    LazySessionOperations,
};
pub use loaders::{LoadBuilder, LoadManyBuilder, LoadStartingWithBuilder, MultiLoaderWithInclude};
pub use raw_document_query::RawDocumentQuery;
pub use revisions::{
    LazyRevisionsOperations, RevisionsForBuilder, RevisionsMetadataForBuilder,
    RevisionsSessionOperations,
};
pub use stream::{
    LoadStartingWithIntoStreamBuilder, StreamIntoBuilder, StreamQueryBuilder, StreamResults,
    StreamStartsWithBuilder, TimeSeriesEntryStream, TimeSeriesStreamResult,
    TimeSeriesStreamResults,
};
pub use time_series::{
    SessionDocumentIncrementalTimeSeries, SessionDocumentRollupTypedTimeSeries,
    SessionDocumentTimeSeries, SessionDocumentTypedIncrementalTimeSeries,
    SessionDocumentTypedTimeSeries, TimeSeriesGetBuilder, TimeSeriesStreamBuilder,
};

use crate::blocking::DocumentStore;
use crate::blocking::runtime::Runtime;
use crate::documents::EventRegistration;
use crate::documents::commands::batches::{
    CommandData, IndexBatchOptions, ReplicationBatchOptions,
};
use crate::documents::conventions::{ChangeTracking, DocumentConventions};
use crate::documents::indexes::IndexCreationTask;
use crate::documents::session::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeQueryEvent, BeforeStoreEvent, ConditionalLoadResult, Doc, Document, DocumentsChanges,
    EntityInfo, JavaScriptArray, JavaScriptDictionary, MetadataDictionary,
    OptimisticConcurrencyMode, SessionDisposingEvent, SessionInfo, TransactionMode,
};
use crate::exceptions::Result;
use crate::http::RequestExecutor;
use chrono::{DateTime, Utc};
use serde::Serialize;
use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// The blocking form of [`crate::DocumentSession`]: a unit of work against one database.
///
/// It tracks the documents it loads ([`Doc`] handles), records new and deleted entities,
/// and writes every change in one batch when [`save_changes`](Self::save_changes) is called.
/// Open one per unit of work with
/// [`DocumentStore::open_session`](crate::blocking::DocumentStore::open_session).
///
/// ```no_run
/// use ravendb_client::Document;
/// use serde::{Deserialize, Serialize};
///
/// #[derive(Debug, Serialize, Deserialize, Document)]
/// #[serde(rename_all = "PascalCase")]
/// struct User {
///     #[serde(default)]
///     id: Option<String>,
///     name: String,
/// }
///
/// # fn demo(store: ravendb_client::blocking::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.store(User { id: None, name: "John".into() })?; // users/1-A
/// session.save_changes()?;
///
/// let loaded = session.load::<User>("users/1-A").wait()?; // no request: already tracked
/// assert!(loaded.is_some_and(|l| l.ptr_eq(&user)));
/// # Ok(()) }
/// ```
pub struct DocumentSession {
    advanced: AdvancedSessionOperations,
}

impl fmt::Debug for DocumentSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&self.advanced.inner, f)
    }
}

impl DocumentSession {
    pub(crate) fn new(inner: crate::DocumentSession, runtime: Runtime) -> Self {
        Self {
            advanced: AdvancedSessionOperations {
                inner,
                store: DocumentStore::from_runtime(runtime),
            },
        }
    }

    /// The async session this one wraps, for the parts of the API that have no blocking
    /// form; run its futures with [`DocumentStore::block_on`].
    pub fn as_async(&mut self) -> &mut crate::DocumentSession {
        &mut self.advanced.inner
    }

    /// Same as [`advanced`](crate::DocumentSession::advanced) in the async API: the
    /// session's less common operations.
    pub fn advanced(&mut self) -> &mut AdvancedSessionOperations {
        &mut self.advanced
    }

    /// Same as [`load`](crate::DocumentSession::load) in the async API: loads a document by
    /// id; finish with `wait()`.
    pub fn load<T: Document>(&mut self, id: impl Into<String>) -> LoadBuilder<'_, T> {
        let (inner, runtime) = self.advanced.parts();
        LoadBuilder::new(inner.load(id), runtime)
    }

    /// Same as [`load_many`](crate::DocumentSession::load_many) in the async API.
    pub fn load_many<T, I, S>(&mut self, ids: I) -> LoadManyBuilder<'_, T>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let (inner, runtime) = self.advanced.parts();
        LoadManyBuilder::new(inner.load_many(ids), runtime)
    }

    /// Same as [`include`](crate::DocumentSession::include) in the async API: documents to
    /// load with the next `load`.
    pub fn include(&mut self, path: impl Into<String>) -> MultiLoaderWithInclude<'_> {
        let (inner, runtime) = self.advanced.parts();
        MultiLoaderWithInclude::new(inner.include(path), runtime)
    }

    /// Same as [`store`](crate::DocumentSession::store) in the async API: tracks a new
    /// entity, generating its id if it has none (which may need a request for a HiLo range).
    pub fn store<T: Document>(&mut self, entity: T) -> Result<Doc<T>> {
        let (inner, runtime) = self.advanced.parts();
        runtime.block_on(inner.store(entity))
    }

    /// Same as [`store_with_id`](crate::DocumentSession::store_with_id) in the async API.
    pub fn store_with_id<T: Document>(
        &mut self,
        entity: T,
        id: impl Into<String>,
    ) -> Result<Doc<T>> {
        self.advanced.inner.store_with_id(entity, id)
    }

    /// Same as [`store_with_change_vector`](crate::DocumentSession::store_with_change_vector)
    /// in the async API.
    pub fn store_with_change_vector<T: Document>(
        &mut self,
        entity: T,
        id: impl Into<String>,
        change_vector: Option<&str>,
    ) -> Result<Doc<T>> {
        self.advanced
            .inner
            .store_with_change_vector(entity, id, change_vector)
    }

    /// Same as [`delete`](crate::DocumentSession::delete) in the async API.
    pub fn delete<T>(&mut self, doc: &Doc<T>) -> Result<()> {
        self.advanced.inner.delete(doc)
    }

    /// Same as [`delete_by_id`](crate::DocumentSession::delete_by_id) in the async API.
    pub fn delete_by_id(&mut self, id: &str) -> Result<()> {
        self.advanced.inner.delete_by_id(id)
    }

    /// Same as
    /// [`delete_by_id_with_change_vector`](crate::DocumentSession::delete_by_id_with_change_vector)
    /// in the async API.
    pub fn delete_by_id_with_change_vector(
        &mut self,
        id: &str,
        expected_change_vector: &str,
    ) -> Result<()> {
        self.advanced
            .inner
            .delete_by_id_with_change_vector(id, expected_change_vector)
    }

    /// Same as [`save_changes`](crate::DocumentSession::save_changes) in the async API:
    /// writes every change in one batch.
    pub fn save_changes(&mut self) -> Result<()> {
        let (inner, runtime) = self.advanced.parts();
        runtime.block_on(inner.save_changes())
    }

    /// Same as [`query`](crate::DocumentSession::query) in the async API: a query on `T`'s
    /// collection.
    pub fn query<T: Document>(&mut self) -> DocumentQuery<'_, T> {
        let (inner, runtime) = self.advanced.parts();
        DocumentQuery::new(inner.query(), runtime)
    }

    /// Same as [`query_index`](crate::DocumentSession::query_index) in the async API.
    pub fn query_index<T: Document>(
        &mut self,
        index_name: impl AsRef<str>,
    ) -> DocumentQuery<'_, T> {
        let (inner, runtime) = self.advanced.parts();
        DocumentQuery::new(inner.query_index(index_name), runtime)
    }

    /// Same as [`query_index_type`](crate::DocumentSession::query_index_type) in the async API.
    pub fn query_index_type<I, T>(&mut self) -> DocumentQuery<'_, T>
    where
        I: IndexCreationTask + Default,
        T: Document,
    {
        let (inner, runtime) = self.advanced.parts();
        DocumentQuery::new(inner.query_index_type::<I, T>(), runtime)
    }

    /// Same as [`query_collection`](crate::DocumentSession::query_collection) in the async API.
    pub fn query_collection<T: Document>(
        &mut self,
        collection_name: impl AsRef<str>,
    ) -> DocumentQuery<'_, T> {
        let (inner, runtime) = self.advanced.parts();
        DocumentQuery::new(inner.query_collection(collection_name), runtime)
    }

    /// Same as [`raw_query`](crate::DocumentSession::raw_query) in the async API: a query
    /// written in RQL.
    pub fn raw_query<T: Document>(&mut self, query: impl Into<String>) -> RawDocumentQuery<'_, T> {
        let (inner, runtime) = self.advanced.parts();
        RawDocumentQuery::new(inner.raw_query(query), runtime)
    }
}

/// The blocking form of [`crate::documents::session::AdvancedSessionOperations`]: the
/// session's less common operations, from [`DocumentSession::advanced`].
pub struct AdvancedSessionOperations {
    inner: crate::DocumentSession,
    store: DocumentStore,
}

impl fmt::Debug for AdvancedSessionOperations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(self.inner_advanced(), f)
    }
}

impl AdvancedSessionOperations {
    /// The async session and the runtime, borrowed apart so a builder can hold both.
    pub(crate) fn parts(&mut self) -> (&mut crate::DocumentSession, &Runtime) {
        (&mut self.inner, self.store.runtime())
    }

    fn inner_advanced(&self) -> &crate::documents::session::AdvancedSessionOperations {
        &self.inner.advanced
    }

    fn advanced_mut(&mut self) -> &mut crate::documents::session::AdvancedSessionOperations {
        self.inner.advanced()
    }

    /// The async session's advanced operations, for the parts of the API that have no
    /// blocking form; run their futures with [`DocumentStore::block_on`].
    pub fn as_async(&mut self) -> &mut crate::documents::session::AdvancedSessionOperations {
        self.inner.advanced()
    }

    /// The store the session was opened from.
    pub fn document_store(&self) -> &DocumentStore {
        &self.store
    }

    /// Same as
    /// [`request_executor`](crate::documents::session::AdvancedSessionOperations::request_executor)
    /// in the async API.
    pub fn request_executor(&self) -> &Arc<RequestExecutor> {
        self.inner_advanced().request_executor()
    }

    /// Same as [`session_info`](crate::documents::session::AdvancedSessionOperations::session_info)
    /// in the async API.
    pub fn session_info(&self) -> &SessionInfo {
        self.inner_advanced().session_info()
    }

    /// Same as
    /// [`database_name`](crate::documents::session::AdvancedSessionOperations::database_name)
    /// in the async API.
    pub fn database_name(&self) -> &str {
        self.inner_advanced().database_name()
    }

    /// Same as
    /// [`store_identifier`](crate::documents::session::AdvancedSessionOperations::store_identifier)
    /// in the async API.
    pub fn store_identifier(&self) -> String {
        self.inner_advanced().store_identifier()
    }

    /// Same as [`conventions`](crate::documents::session::AdvancedSessionOperations::conventions)
    /// in the async API.
    pub fn conventions(&self) -> &DocumentConventions {
        self.inner_advanced().conventions()
    }

    /// Same as
    /// [`number_of_requests`](crate::documents::session::AdvancedSessionOperations::number_of_requests)
    /// in the async API.
    pub fn number_of_requests(&self) -> i32 {
        self.inner_advanced().number_of_requests()
    }

    /// Same as
    /// [`max_number_of_requests_per_session`](crate::documents::session::AdvancedSessionOperations::max_number_of_requests_per_session)
    /// in the async API.
    pub fn max_number_of_requests_per_session(&self) -> i32 {
        self.inner_advanced().max_number_of_requests_per_session()
    }

    /// Same as
    /// [`set_max_number_of_requests_per_session`](crate::documents::session::AdvancedSessionOperations::set_max_number_of_requests_per_session)
    /// in the async API.
    pub fn set_max_number_of_requests_per_session(&mut self, max: i32) {
        self.advanced_mut()
            .set_max_number_of_requests_per_session(max);
    }

    /// Same as
    /// [`optimistic_concurrency_mode`](crate::documents::session::AdvancedSessionOperations::optimistic_concurrency_mode)
    /// in the async API (RavenDB 7.2).
    pub fn optimistic_concurrency_mode(&self) -> OptimisticConcurrencyMode {
        self.inner_advanced().optimistic_concurrency_mode()
    }

    /// Same as
    /// [`set_optimistic_concurrency_mode`](crate::documents::session::AdvancedSessionOperations::set_optimistic_concurrency_mode)
    /// in the async API (RavenDB 7.2).
    pub fn set_optimistic_concurrency_mode(
        &mut self,
        mode: OptimisticConcurrencyMode,
    ) -> Result<()> {
        self.advanced_mut().set_optimistic_concurrency_mode(mode)
    }

    /// Same as
    /// [`register_for_concurrency_check`](crate::documents::session::AdvancedSessionOperations::register_for_concurrency_check)
    /// in the async API (RavenDB 7.2).
    pub fn register_for_concurrency_check(
        &mut self,
        id: &str,
        change_vector: Option<&str>,
    ) -> Result<()> {
        self.advanced_mut()
            .register_for_concurrency_check(id, change_vector)
    }

    /// Same as
    /// [`use_optimistic_concurrency`](crate::documents::session::AdvancedSessionOperations::use_optimistic_concurrency)
    /// in the async API, which RavenDB 7.2 deprecates.
    #[deprecated(note = "use `optimistic_concurrency_mode` instead")]
    pub fn use_optimistic_concurrency(&self) -> bool {
        #[allow(deprecated)]
        self.inner_advanced().use_optimistic_concurrency()
    }

    /// Same as
    /// [`set_use_optimistic_concurrency`](crate::documents::session::AdvancedSessionOperations::set_use_optimistic_concurrency)
    /// in the async API, which RavenDB 7.2 deprecates. Fails when the mode was set, as the
    /// async method does.
    #[deprecated(note = "use `set_optimistic_concurrency_mode` instead")]
    pub fn set_use_optimistic_concurrency(
        &mut self,
        use_optimistic_concurrency: bool,
    ) -> Result<()> {
        #[allow(deprecated)]
        self.advanced_mut()
            .set_use_optimistic_concurrency(use_optimistic_concurrency)
    }

    /// Same as
    /// [`transaction_mode`](crate::documents::session::AdvancedSessionOperations::transaction_mode)
    /// in the async API.
    pub fn transaction_mode(&self) -> TransactionMode {
        self.inner_advanced().transaction_mode()
    }

    /// Same as
    /// [`set_transaction_mode`](crate::documents::session::AdvancedSessionOperations::set_transaction_mode)
    /// in the async API.
    pub fn set_transaction_mode(&mut self, mode: TransactionMode) {
        self.advanced_mut().set_transaction_mode(mode);
    }

    /// Same as
    /// [`change_tracking`](crate::documents::session::AdvancedSessionOperations::change_tracking)
    /// in the async API.
    pub fn change_tracking(&self) -> ChangeTracking {
        self.inner_advanced().change_tracking()
    }

    /// Same as [`is_tracking`](crate::documents::session::AdvancedSessionOperations::is_tracking)
    /// in the async API.
    pub fn is_tracking(&self) -> bool {
        self.inner_advanced().is_tracking()
    }

    /// Same as [`is_loaded`](crate::documents::session::AdvancedSessionOperations::is_loaded)
    /// in the async API.
    pub fn is_loaded(&self, id: &str) -> bool {
        self.inner_advanced().is_loaded(id)
    }

    /// Same as
    /// [`get_document_id`](crate::documents::session::AdvancedSessionOperations::get_document_id)
    /// in the async API.
    pub fn get_document_id<T>(&self, doc: &Doc<T>) -> Option<String> {
        self.inner_advanced().get_document_id(doc)
    }

    /// Same as [`metadata_for`](crate::documents::session::AdvancedSessionOperations::metadata_for)
    /// in the async API.
    pub fn metadata_for<T>(&mut self, doc: &Doc<T>) -> Result<MetadataDictionary<'_>> {
        self.advanced_mut().metadata_for(doc)
    }

    /// Same as
    /// [`change_vector_for`](crate::documents::session::AdvancedSessionOperations::change_vector_for)
    /// in the async API.
    pub fn change_vector_for<T>(&self, doc: &Doc<T>) -> Result<Option<String>> {
        self.inner_advanced().change_vector_for(doc)
    }

    /// Same as
    /// [`last_modified_for`](crate::documents::session::AdvancedSessionOperations::last_modified_for)
    /// in the async API.
    pub fn last_modified_for<T>(&self, doc: &Doc<T>) -> Result<Option<DateTime<Utc>>> {
        self.inner_advanced().last_modified_for(doc)
    }

    /// Same as [`counters_for`](crate::documents::session::AdvancedSessionOperations::counters_for)
    /// in the async API: the names of the document's counters, from its metadata.
    pub fn counters_for<T>(&self, doc: &Doc<T>) -> Result<Option<Vec<String>>> {
        self.inner_advanced().counters_for(doc)
    }

    /// Same as
    /// [`time_series_for`](crate::documents::session::AdvancedSessionOperations::time_series_for)
    /// in the async API: the names of the document's time series, from its metadata.
    pub fn time_series_for<T>(&self, doc: &Doc<T>) -> Result<Vec<String>> {
        self.inner_advanced().time_series_for(doc)
    }

    /// Same as [`has_changes`](crate::documents::session::AdvancedSessionOperations::has_changes)
    /// in the async API.
    pub fn has_changes(&self) -> bool {
        self.inner_advanced().has_changes()
    }

    /// Same as [`has_changed`](crate::documents::session::AdvancedSessionOperations::has_changed)
    /// in the async API.
    pub fn has_changed<T>(&self, doc: &Doc<T>) -> bool {
        self.inner_advanced().has_changed(doc)
    }

    /// Same as [`what_changed`](crate::documents::session::AdvancedSessionOperations::what_changed)
    /// in the async API.
    pub fn what_changed(&self) -> Result<HashMap<String, Vec<DocumentsChanges>>> {
        self.inner_advanced().what_changed()
    }

    /// Same as
    /// [`what_changed_for`](crate::documents::session::AdvancedSessionOperations::what_changed_for)
    /// in the async API.
    pub fn what_changed_for<T>(&self, doc: &Doc<T>) -> Result<Vec<DocumentsChanges>> {
        self.inner_advanced().what_changed_for(doc)
    }

    /// Same as
    /// [`ignore_changes_for`](crate::documents::session::AdvancedSessionOperations::ignore_changes_for)
    /// in the async API.
    pub fn ignore_changes_for<T>(&mut self, doc: &Doc<T>) -> Result<()> {
        self.advanced_mut().ignore_changes_for(doc)
    }

    /// Same as [`evict`](crate::documents::session::AdvancedSessionOperations::evict) in the
    /// async API.
    pub fn evict<T>(&mut self, doc: &Doc<T>) {
        self.advanced_mut().evict(doc);
    }

    /// Same as [`clear`](crate::documents::session::AdvancedSessionOperations::clear) in the
    /// async API.
    pub fn clear(&mut self) {
        self.advanced_mut().clear();
    }

    /// Same as [`defer`](crate::documents::session::AdvancedSessionOperations::defer) in the
    /// async API.
    pub fn defer<C: CommandData + 'static>(&mut self, command: C) {
        self.advanced_mut().defer(command);
    }

    /// Same as
    /// [`deferred_commands_count`](crate::documents::session::AdvancedSessionOperations::deferred_commands_count)
    /// in the async API.
    pub fn deferred_commands_count(&self) -> usize {
        self.inner_advanced().deferred_commands_count()
    }

    /// Same as
    /// [`wait_for_replication_after_save_changes`](crate::documents::session::AdvancedSessionOperations::wait_for_replication_after_save_changes)
    /// in the async API.
    pub fn wait_for_replication_after_save_changes(
        &mut self,
        configure: impl FnOnce(ReplicationBatchOptions) -> ReplicationBatchOptions,
    ) {
        self.advanced_mut()
            .wait_for_replication_after_save_changes(configure);
    }

    /// Same as
    /// [`wait_for_indexes_after_save_changes`](crate::documents::session::AdvancedSessionOperations::wait_for_indexes_after_save_changes)
    /// in the async API.
    pub fn wait_for_indexes_after_save_changes(
        &mut self,
        configure: impl FnOnce(IndexBatchOptions) -> IndexBatchOptions,
    ) {
        self.advanced_mut()
            .wait_for_indexes_after_save_changes(configure);
    }

    /// Same as
    /// [`tracked_entities`](crate::documents::session::AdvancedSessionOperations::tracked_entities)
    /// in the async API.
    pub fn tracked_entities(&self) -> HashMap<String, EntityInfo> {
        self.inner_advanced().tracked_entities()
    }

    /// Same as
    /// [`external_state`](crate::documents::session::AdvancedSessionOperations::external_state)
    /// in the async API.
    pub fn external_state(&mut self) -> &mut HashMap<String, Box<dyn Any + Send + Sync>> {
        self.advanced_mut().external_state()
    }
}

/// Requests.
impl AdvancedSessionOperations {
    /// Same as
    /// [`load_starting_with`](crate::documents::session::AdvancedSessionOperations::load_starting_with)
    /// in the async API; finish with `wait()`.
    pub fn load_starting_with<T: Document>(
        &mut self,
        id_prefix: impl Into<String>,
    ) -> LoadStartingWithBuilder<'_, T> {
        let (inner, runtime) = self.parts();
        LoadStartingWithBuilder::new(inner.advanced().load_starting_with(id_prefix), runtime)
    }

    /// Same as [`refresh`](crate::documents::session::AdvancedSessionOperations::refresh) in
    /// the async API.
    pub fn refresh<T: Document>(&mut self, doc: &Doc<T>) -> Result<()> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.advanced().refresh(doc))
    }

    /// Same as [`refresh_many`](crate::documents::session::AdvancedSessionOperations::refresh_many)
    /// in the async API.
    pub fn refresh_many<T: Document>(&mut self, docs: &[Doc<T>]) -> Result<()> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.advanced().refresh_many(docs))
    }

    /// Same as [`exists`](crate::documents::session::AdvancedSessionOperations::exists) in
    /// the async API.
    pub fn exists(&mut self, id: &str) -> Result<bool> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.advanced().exists(id))
    }

    /// Same as
    /// [`conditional_load`](crate::documents::session::AdvancedSessionOperations::conditional_load)
    /// in the async API.
    pub fn conditional_load<T: Document>(
        &mut self,
        id: &str,
        change_vector: &str,
    ) -> Result<ConditionalLoadResult<T>> {
        let (inner, runtime) = self.parts();
        runtime.block_on(inner.advanced().conditional_load(id, change_vector))
    }

    /// Same as
    /// [`document_query`](crate::documents::session::AdvancedSessionOperations::document_query)
    /// in the async API.
    pub fn document_query<T: Document>(
        &mut self,
        index_name: Option<&str>,
        collection_name: Option<&str>,
        is_map_reduce: bool,
    ) -> DocumentQuery<'_, T> {
        let (inner, runtime) = self.parts();
        DocumentQuery::new(
            inner
                .advanced()
                .document_query(index_name, collection_name, is_map_reduce),
            runtime,
        )
    }

    /// Same as [`raw_query`](crate::documents::session::AdvancedSessionOperations::raw_query)
    /// in the async API.
    pub fn raw_query<T: Document>(&mut self, query: impl Into<String>) -> RawDocumentQuery<'_, T> {
        let (inner, runtime) = self.parts();
        RawDocumentQuery::new(inner.advanced().raw_query(query), runtime)
    }
}

/// Patches, recorded and sent with `save_changes`.
impl AdvancedSessionOperations {
    /// Same as [`patch`](crate::documents::session::AdvancedSessionOperations::patch) in the
    /// async API.
    pub fn patch<V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        self.advanced_mut().patch(id, path, value)
    }

    /// Same as [`patch_entity`](crate::documents::session::AdvancedSessionOperations::patch_entity)
    /// in the async API.
    pub fn patch_entity<T, V: Serialize + ?Sized>(
        &mut self,
        doc: &Doc<T>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        self.advanced_mut().patch_entity(doc, path, value)
    }

    /// Same as [`increment`](crate::documents::session::AdvancedSessionOperations::increment)
    /// in the async API.
    pub fn increment<V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        self.advanced_mut().increment(id, path, value)
    }

    /// Same as
    /// [`increment_entity`](crate::documents::session::AdvancedSessionOperations::increment_entity)
    /// in the async API.
    pub fn increment_entity<T, V: Serialize + ?Sized>(
        &mut self,
        doc: &Doc<T>,
        path: &str,
        value: &V,
    ) -> Result<()> {
        self.advanced_mut().increment_entity(doc, path, value)
    }

    /// Same as
    /// [`add_or_increment`](crate::documents::session::AdvancedSessionOperations::add_or_increment)
    /// in the async API.
    pub fn add_or_increment<T: Document, V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        entity: &T,
        path: &str,
        value: &V,
    ) -> Result<()> {
        self.advanced_mut()
            .add_or_increment(id, entity, path, value)
    }

    /// Same as [`add_or_patch`](crate::documents::session::AdvancedSessionOperations::add_or_patch)
    /// in the async API.
    pub fn add_or_patch<T: Document, V: Serialize + ?Sized>(
        &mut self,
        id: impl Into<String>,
        entity: &T,
        path: &str,
        value: &V,
    ) -> Result<()> {
        self.advanced_mut().add_or_patch(id, entity, path, value)
    }

    /// Same as
    /// [`add_or_patch_array`](crate::documents::session::AdvancedSessionOperations::add_or_patch_array)
    /// in the async API.
    pub fn add_or_patch_array<T, F>(
        &mut self,
        id: impl Into<String>,
        entity: &T,
        path: &str,
        adder: F,
    ) -> Result<()>
    where
        T: Document,
        F: FnOnce(JavaScriptArray) -> JavaScriptArray,
    {
        self.advanced_mut()
            .add_or_patch_array(id, entity, path, adder)
    }

    /// Same as [`patch_array`](crate::documents::session::AdvancedSessionOperations::patch_array)
    /// in the async API.
    pub fn patch_array<F>(&mut self, id: impl Into<String>, path: &str, adder: F) -> Result<()>
    where
        F: FnOnce(JavaScriptArray) -> JavaScriptArray,
    {
        self.advanced_mut().patch_array(id, path, adder)
    }

    /// Same as
    /// [`patch_array_entity`](crate::documents::session::AdvancedSessionOperations::patch_array_entity)
    /// in the async API.
    pub fn patch_array_entity<T, F>(&mut self, doc: &Doc<T>, path: &str, adder: F) -> Result<()>
    where
        F: FnOnce(JavaScriptArray) -> JavaScriptArray,
    {
        self.advanced_mut().patch_array_entity(doc, path, adder)
    }

    /// Same as
    /// [`patch_dictionary`](crate::documents::session::AdvancedSessionOperations::patch_dictionary)
    /// in the async API.
    pub fn patch_dictionary<F>(&mut self, id: impl Into<String>, path: &str, adder: F) -> Result<()>
    where
        F: FnOnce(JavaScriptDictionary) -> JavaScriptDictionary,
    {
        self.advanced_mut().patch_dictionary(id, path, adder)
    }

    /// Same as
    /// [`patch_dictionary_entity`](crate::documents::session::AdvancedSessionOperations::patch_dictionary_entity)
    /// in the async API.
    pub fn patch_dictionary_entity<T, F>(
        &mut self,
        doc: &Doc<T>,
        path: &str,
        adder: F,
    ) -> Result<()>
    where
        F: FnOnce(JavaScriptDictionary) -> JavaScriptDictionary,
    {
        self.advanced_mut()
            .patch_dictionary_entity(doc, path, adder)
    }
}

/// Session events. The handlers run inside the store's runtime: they must not call the
/// blocking API.
impl AdvancedSessionOperations {
    /// Same as
    /// [`on_before_store`](crate::documents::session::AdvancedSessionOperations::on_before_store)
    /// in the async API.
    pub fn on_before_store(
        &mut self,
        handler: impl Fn(&mut BeforeStoreEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_before_store(handler)
    }

    /// Same as
    /// [`on_after_save_changes`](crate::documents::session::AdvancedSessionOperations::on_after_save_changes)
    /// in the async API.
    pub fn on_after_save_changes(
        &mut self,
        handler: impl Fn(&AfterSaveChangesEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_after_save_changes(handler)
    }

    /// Same as
    /// [`on_before_delete`](crate::documents::session::AdvancedSessionOperations::on_before_delete)
    /// in the async API.
    pub fn on_before_delete(
        &mut self,
        handler: impl Fn(&BeforeDeleteEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_before_delete(handler)
    }

    /// Same as
    /// [`on_before_query`](crate::documents::session::AdvancedSessionOperations::on_before_query)
    /// in the async API.
    pub fn on_before_query(
        &mut self,
        handler: impl Fn(&mut BeforeQueryEvent<'_, '_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_before_query(handler)
    }

    /// Same as
    /// [`on_before_conversion_to_document`](crate::documents::session::AdvancedSessionOperations::on_before_conversion_to_document)
    /// in the async API.
    pub fn on_before_conversion_to_document(
        &mut self,
        handler: impl Fn(&BeforeConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut()
            .on_before_conversion_to_document(handler)
    }

    /// Same as
    /// [`on_after_conversion_to_document`](crate::documents::session::AdvancedSessionOperations::on_after_conversion_to_document)
    /// in the async API.
    pub fn on_after_conversion_to_document(
        &mut self,
        handler: impl Fn(&mut AfterConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_after_conversion_to_document(handler)
    }

    /// Same as
    /// [`on_before_conversion_to_entity`](crate::documents::session::AdvancedSessionOperations::on_before_conversion_to_entity)
    /// in the async API.
    pub fn on_before_conversion_to_entity(
        &mut self,
        handler: impl Fn(&mut BeforeConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_before_conversion_to_entity(handler)
    }

    /// Same as
    /// [`on_after_conversion_to_entity`](crate::documents::session::AdvancedSessionOperations::on_after_conversion_to_entity)
    /// in the async API.
    pub fn on_after_conversion_to_entity(
        &mut self,
        handler: impl Fn(&mut AfterConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_after_conversion_to_entity(handler)
    }

    /// Same as
    /// [`on_session_disposing`](crate::documents::session::AdvancedSessionOperations::on_session_disposing)
    /// in the async API.
    pub fn on_session_disposing(
        &mut self,
        handler: impl Fn(&SessionDisposingEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.advanced_mut().on_session_disposing(handler)
    }
}
