//! Port of `IAsyncAdvancedSessionOperations` (`Raven.Client/Documents/Session/IAdvancedSessionOperations.cs`,
//! `IAsyncAdvancedSessionOperations.cs`) and the state of `InMemoryDocumentSessionOperations`:
//! what `session.advanced()` returns.
//!
//! In C# `Advanced` returns the session itself, typed as the advanced interface. Here the
//! session's state and its advanced operations are [`AdvancedSessionOperations`], and
//! [`DocumentSession`](super::DocumentSession) wraps it with the everyday API. Other features
//! (lazy operations, attachments, counters, revisions, cluster transactions, queries) add
//! their own `impl AdvancedSessionOperations` blocks.

use super::doc::{Doc, EntityKey};
use super::document::Document;
use super::document_info::DocumentInfo;
use super::documents_changes::DocumentsChanges;
use super::events::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeQueryEvent, BeforeStoreEvent, SessionDisposingEvent, SessionEvents,
};
use super::in_memory_document_session_operations::{DeferredCommand, DeferredKey, id_key};
use super::loaders::LoadStartingWithBuilder;
use super::metadata::MetadataDictionary;
use super::tracked_entities_holder::TrackedEntitiesHolder;
use super::{ForceRevisionStrategy, OptimisticConcurrencyMode, SessionInfo, TransactionMode};
use crate::DocumentStore;
use crate::constants::documents::metadata;
use crate::documents::commands::batches::{
    BatchOptions, CommandData, IndexBatchOptions, ReplicationBatchOptions,
};
use crate::documents::commands::{
    ConditionalGetDocumentsCommand, GetDocumentsCommand, HeadDocumentCommand,
};
use crate::documents::conventions::{ChangeTracking, DocumentConventions};
use crate::documents::events::EventRegistration;
use crate::documents::identity::GenerateEntityIdOnTheClient;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RequestExecutor};
use chrono::{DateTime, Utc};
use http::StatusCode;
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

/// The session's state and its advanced operations: what
/// [`DocumentSession::advanced`](super::DocumentSession::advanced) returns (C#'s
/// `session.Advanced`).
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.load::<User>("users/1").await?.expect("exists");
/// user.modify(|u| u.name = "Jane".into());
///
/// let advanced = session.advanced();
/// assert!(advanced.has_changed(&user));
/// let changes = advanced.what_changed_for(&user)?;
/// assert_eq!(changes[0].field_name, "name");
/// advanced.evict(&user); // forget it: save_changes won't write it
/// # Ok(()) }
/// ```
pub struct AdvancedSessionOperations {
    pub(crate) store: DocumentStore,
    pub(crate) database: String,
    pub(crate) request_executor: Arc<RequestExecutor>,
    pub(crate) conventions: DocumentConventions,
    pub(crate) session_info: SessionInfo,
    pub(crate) no_tracking: bool,
    pub(crate) transaction_mode: TransactionMode,
    pub(crate) disable_atomic_document_writes_in_cluster_wide_transaction: Option<bool>,
    /// Port of `_optimisticConcurrencyMode`.
    pub(crate) optimistic_concurrency_mode: OptimisticConcurrencyMode,
    /// Port of `_useOptimisticConcurrencyWasSet`.
    pub(crate) use_optimistic_concurrency_was_set: bool,
    /// Port of `_optimisticConcurrencyModeWasSet`.
    pub(crate) optimistic_concurrency_mode_was_set: bool,
    /// Port of `TrackedEntities` (7.2).
    pub(crate) tracked_entities_holder: TrackedEntitiesHolder,
    pub(crate) max_number_of_requests_per_session: i32,
    pub(crate) number_of_requests: i32,
    pub(crate) change_tracking: ChangeTracking,
    pub(crate) generate_entity_id_on_the_client: GenerateEntityIdOnTheClient,
    /// Port of `DocumentsByEntity`.
    pub(crate) documents_by_entity: HashMap<EntityKey, DocumentInfo>,
    /// Port of `DocumentsById`, by lower-cased id.
    pub(crate) documents_by_id: HashMap<String, EntityKey>,
    /// Port of `IncludedDocumentsById`: documents from includes and loads, kept as JSON until
    /// they are loaded with a type, by lower-cased id.
    pub(crate) included_documents_by_id: HashMap<String, Value>,
    /// Port of `_knownMissingIds`, lower-cased.
    pub(crate) known_missing_ids: HashSet<String>,
    /// Port of `DeferredCommands`.
    pub(crate) deferred_commands: Vec<DeferredCommand>,
    /// Port of `DeferredCommandsDictionary`: indexes into `deferred_commands`.
    pub(crate) deferred_commands_dictionary: HashMap<DeferredKey, usize>,
    /// Port of `IdsForCreatingForcedRevisions`, by lower-cased id (the id as given, and the
    /// strategy).
    pub(crate) ids_for_creating_forced_revisions: HashMap<String, (String, ForceRevisionStrategy)>,
    /// Port of `_saveChangesOptions`.
    pub(crate) save_changes_options: Option<BatchOptions>,
    pub(crate) events: SessionEvents,
    pub(crate) seq: u64,
    /// Port of `PendingLazyOperations`.
    pub(crate) pending_lazy_operations: Vec<super::operations::lazy::PendingLazyOperation>,
    /// Identifies this session to the [`Lazy`](super::Lazy) values it hands out.
    pub(crate) instance_id: u64,
    /// Port of `CountersByDocId`.
    pub(crate) counters_by_doc_id: super::session_counters::CountersByDocId,
    /// Port of `TimeSeriesByDocId`.
    pub(crate) time_series_by_doc_id: super::session_time_series::TimeSeriesByDocId,
    /// Port of `IncludeRevisionsByChangeVector` and `IncludeRevisionsIdByDateTimeBefore`.
    pub(crate) included_revisions: super::session_revisions::IncludedRevisions,
    /// Port of the cluster-transaction session (`GetClusterSession()`).
    pub(crate) cluster_session: super::cluster_transaction::ClusterTransactionState,
    /// Port of `_valsCount` and `_customCount`: argument numbering of the session's patches.
    pub(crate) patch_values_count: usize,
    pub(crate) patch_custom_count: usize,
    /// Port of `ExternalState`.
    pub(crate) external_state: HashMap<String, Box<dyn std::any::Any + Send + Sync>>,
}

impl fmt::Debug for AdvancedSessionOperations {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AdvancedSessionOperations")
            .field("database", &self.database)
            .field("no_tracking", &self.no_tracking)
            .field("tracked_entities", &self.tracked_count())
            .field("number_of_requests", &self.number_of_requests)
            .finish_non_exhaustive()
    }
}

/// Port of `ConditionalLoadAsync`'s result: the entity, if the document changed, and the
/// document's change vector.
#[derive(Debug)]
#[non_exhaustive]
pub struct ConditionalLoadResult<T> {
    /// The entity: `None` if the document still has the given change vector, or doesn't
    /// exist.
    pub entity: Option<Doc<T>>,
    /// The document's change vector: the given one if it didn't change, `None` if the
    /// document doesn't exist.
    pub change_vector: Option<String>,
}

/// Session and store information.
impl AdvancedSessionOperations {
    /// Port of `DocumentStore`: the store the session was opened from.
    pub fn document_store(&self) -> &DocumentStore {
        &self.store
    }

    /// Port of `RequestExecutor`: the executor the session sends its requests with.
    pub fn request_executor(&self) -> &Arc<RequestExecutor> {
        &self.request_executor
    }

    /// Port of `SessionInfo`: the session's id for load balancing and its cluster
    /// transaction index.
    pub fn session_info(&self) -> &SessionInfo {
        &self.session_info
    }

    /// Port of `DatabaseName`.
    pub fn database_name(&self) -> &str {
        &self.database
    }

    /// Port of `StoreIdentifier`: the store's
    /// [`identifier`](crate::DocumentStore::identifier) and the session's database, joined
    /// by `;`. It names where the session's requests go, for logs.
    pub fn store_identifier(&self) -> String {
        format!("{};{}", self.store.identifier(), self.database)
    }

    /// Port of `Conventions`: the conventions of the session's request executor.
    pub fn conventions(&self) -> &DocumentConventions {
        &self.conventions
    }

    /// Port of `NumberOfRequests`: requests this session sent so far.
    pub fn number_of_requests(&self) -> i32 {
        self.number_of_requests
    }

    /// Port of `MaxNumberOfRequestsPerSession` (from the conventions, 30 by default). A
    /// request past it fails with [`Error::InvalidOperation`].
    pub fn max_number_of_requests_per_session(&self) -> i32 {
        self.max_number_of_requests_per_session
    }

    /// Sets [`max_number_of_requests_per_session`](Self::max_number_of_requests_per_session).
    pub fn set_max_number_of_requests_per_session(&mut self, max: i32) {
        self.max_number_of_requests_per_session = max;
    }

    /// Port of `OptimisticConcurrencyMode` (7.2; from the session options or the
    /// conventions): which documents `save_changes` checks for concurrent changes.
    ///
    /// - [`Writes`](OptimisticConcurrencyMode::Writes): the documents it writes or deletes
    ///   must not have changed on the server since the session read them (new ones must not
    ///   exist yet).
    /// - [`WritesAndReads`](OptimisticConcurrencyMode::WritesAndReads): also every document
    ///   the session read (loaded, included or found missing), even if it doesn't write it.
    ///   Reads are tracked only when the session was opened with this mode.
    pub fn optimistic_concurrency_mode(&self) -> OptimisticConcurrencyMode {
        self.optimistic_concurrency_mode
    }

    /// Sets [`optimistic_concurrency_mode`](Self::optimistic_concurrency_mode). Fails with
    /// [`Error::InvalidOperation`] after the deprecated
    /// [`set_use_optimistic_concurrency`](Self::set_use_optimistic_concurrency), as in C#.
    pub fn set_optimistic_concurrency_mode(
        &mut self,
        mode: OptimisticConcurrencyMode,
    ) -> Result<()> {
        if self.use_optimistic_concurrency_was_set {
            return Err(Error::invalid_operation(
                "optimistic_concurrency_mode cannot be set when use_optimistic_concurrency was set. Please use optimistic_concurrency_mode instead of use_optimistic_concurrency.",
            ));
        }
        self.optimistic_concurrency_mode_was_set = true;
        self.optimistic_concurrency_mode = mode;
        Ok(())
    }

    /// Port of the deprecated `UseOptimisticConcurrency`: whether
    /// [`optimistic_concurrency_mode`](Self::optimistic_concurrency_mode) is anything but
    /// [`OptimisticConcurrencyMode::None`].
    #[deprecated(note = "use `optimistic_concurrency_mode` instead")]
    pub fn use_optimistic_concurrency(&self) -> bool {
        self.optimistic_concurrency_mode != OptimisticConcurrencyMode::None
    }

    /// Port of the deprecated `UseOptimisticConcurrency` setter: true sets
    /// [`OptimisticConcurrencyMode::Writes`], false [`OptimisticConcurrencyMode::None`].
    /// Fails with [`Error::InvalidOperation`] when the session options or
    /// [`set_optimistic_concurrency_mode`](Self::set_optimistic_concurrency_mode) set the
    /// mode, as in C#.
    #[deprecated(note = "use `set_optimistic_concurrency_mode` instead")]
    pub fn set_use_optimistic_concurrency(
        &mut self,
        use_optimistic_concurrency: bool,
    ) -> Result<()> {
        if self.optimistic_concurrency_mode_was_set {
            return Err(Error::invalid_operation(
                "use_optimistic_concurrency cannot be set when optimistic_concurrency_mode was set. Please use optimistic_concurrency_mode instead of use_optimistic_concurrency.",
            ));
        }
        self.use_optimistic_concurrency_was_set = true;
        self.optimistic_concurrency_mode = if use_optimistic_concurrency {
            OptimisticConcurrencyMode::Writes
        } else {
            OptimisticConcurrencyMode::None
        };
        Ok(())
    }

    /// Port of `RegisterForConcurrencyCheck` (7.2): the next successful `save_changes` fails
    /// with [`Error::Concurrency`] unless document `id` still has `change_vector` on the
    /// server, whether or not the session writes it, in every
    /// [`optimistic_concurrency_mode`](Self::optimistic_concurrency_mode).
    ///
    /// An empty change vector asserts that the document doesn't exist; `None` turns the check
    /// off for the id, including the one
    /// [`WritesAndReads`](OptimisticConcurrencyMode::WritesAndReads) makes for what the
    /// session read. The last registration for an id wins, and [`clear`](Self::clear) drops
    /// them. The check is sent in the save's batch, so a session with only registrations
    /// still sends one request. Not supported by cluster-wide sessions (`save_changes` fails
    /// with [`Error::NotSupported`]) or sessions without tracking. Fails with
    /// [`Error::InvalidArgument`] for an empty id.
    pub fn register_for_concurrency_check(
        &mut self,
        id: &str,
        change_vector: Option<&str>,
    ) -> Result<()> {
        if id.is_empty() {
            return Err(Error::invalid_argument(
                "Value cannot be null. (Parameter 'id')",
            ));
        }
        self.tracked_entities_holder
            .force_register(id, change_vector.map(str::to_owned));
        Ok(())
    }

    /// Port of `TransactionMode`.
    pub fn transaction_mode(&self) -> TransactionMode {
        self.transaction_mode
    }

    /// Port of `SetTransactionMode`.
    pub fn set_transaction_mode(&mut self, mode: TransactionMode) {
        self.transaction_mode = mode;
    }

    /// How the session finds changed entities (from the session options or the
    /// conventions).
    pub fn change_tracking(&self) -> ChangeTracking {
        self.change_tracking
    }

    /// Whether the session tracks entities (`false` for sessions opened with
    /// [`no_tracking`](super::SessionOptions::no_tracking)).
    pub fn is_tracking(&self) -> bool {
        !self.no_tracking
    }
}

/// Tracked entities.
impl AdvancedSessionOperations {
    /// Port of `IsLoaded`: whether the session tracks the document with this id, holds it
    /// from an include, or knows it is missing or deleted.
    pub fn is_loaded(&self, id: &str) -> bool {
        self.is_loaded_or_deleted(id)
    }

    /// Port of `GetDocumentId`: the id of a tracked entity (`None` if the session doesn't
    /// track it, or if the server hasn't assigned its id yet).
    pub fn get_document_id<T>(&self, doc: &Doc<T>) -> Option<String> {
        self.documents_by_entity
            .get(&doc.key())
            .map(|info| info.id.clone())
            .filter(|id| !id.is_empty())
    }

    /// Port of `GetMetadataFor`: the `@metadata` of a tracked entity. Changes to it are saved
    /// by the next `save_changes`.
    pub fn metadata_for<T>(&mut self, doc: &Doc<T>) -> Result<MetadataDictionary<'_>> {
        let info = self.document_info_mut(doc)?;
        Ok(MetadataDictionary::new(
            &mut info.metadata,
            &mut info.metadata_changed,
        ))
    }

    /// Port of `GetChangeVectorFor`: the change vector of a tracked entity (`None` for a new
    /// entity not saved yet).
    pub fn change_vector_for<T>(&self, doc: &Doc<T>) -> Result<Option<String>> {
        let info = self.document_info(doc)?;
        Ok(info
            .metadata
            .get(metadata::CHANGE_VECTOR)
            .and_then(Value::as_str)
            .map(str::to_owned)
            .or_else(|| info.change_vector.clone())
            .filter(|cv| !cv.is_empty()))
    }

    /// Port of `GetLastModifiedFor`: when a tracked entity's document was last modified
    /// (`None` for a new entity not saved yet).
    pub fn last_modified_for<T>(&self, doc: &Doc<T>) -> Result<Option<DateTime<Utc>>> {
        let info = self.document_info(doc)?;
        match info
            .metadata
            .get(metadata::LAST_MODIFIED)
            .and_then(Value::as_str)
        {
            Some(text) => crate::serde::parse_date_time(text).map(Some),
            None => Ok(None),
        }
    }

    /// Port of `GetCountersFor`: the names of a tracked entity's counters, as of its last
    /// load or save (`None` if it has none).
    pub fn counters_for<T>(&self, doc: &Doc<T>) -> Result<Option<Vec<String>>> {
        let info = self.document_info(doc)?;
        Ok(names_in(info, metadata::COUNTERS))
    }

    /// Port of `GetTimeSeriesFor`: the names of a tracked entity's time series, as of its
    /// last load or save.
    pub fn time_series_for<T>(&self, doc: &Doc<T>) -> Result<Vec<String>> {
        let info = self.document_info(doc)?;
        Ok(names_in(info, metadata::TIME_SERIES).unwrap_or_default())
    }

    /// Port of `HasChanges`: whether `save_changes` has anything to write (changed, new or
    /// deleted entities, or deferred commands).
    pub fn has_changes(&self) -> bool {
        self.has_changes_internal()
    }

    /// Port of `HasChanged(entity)`: whether a tracked entity differs from its document as
    /// loaded or last saved. `false` for entities the session doesn't track.
    pub fn has_changed<T>(&self, doc: &Doc<T>) -> bool {
        self.has_changed_internal(doc)
    }

    /// Port of `WhatChanged`: the changes `save_changes` would write, by document id.
    pub fn what_changed(&self) -> Result<HashMap<String, Vec<DocumentsChanges>>> {
        self.what_changed_internal()
    }

    /// Port of `WhatChangedFor(entity)`: the changes of one tracked entity.
    pub fn what_changed_for<T>(&self, doc: &Doc<T>) -> Result<Vec<DocumentsChanges>> {
        self.what_changed_for_internal(doc)
    }

    /// Port of `IgnoreChangesFor`: `save_changes` never writes this entity (it stays
    /// tracked, so loading its id returns it).
    pub fn ignore_changes_for<T>(&mut self, doc: &Doc<T>) -> Result<()> {
        self.document_info_mut(doc)?.ignore_changes = true;
        Ok(())
    }

    /// Port of `Evict`: the session stops tracking the entity. The handle keeps working as a
    /// plain value, `save_changes` no longer writes it, and loading its id sends a request
    /// again.
    pub fn evict<T>(&mut self, doc: &Doc<T>) {
        self.evict_internal(doc);
    }

    /// Port of `Clear`: the session forgets every entity, include, known-missing id and
    /// deferred command.
    pub fn clear(&mut self) {
        self.clear_internal();
    }

    /// Port of `Defer`: adds a raw command to the batch of the next `save_changes` (after the
    /// session's own puts and deletes). A deferred
    /// [`PatchCommandData`](crate::documents::commands::batches::PatchCommandData) on a
    /// tracked document updates the entity with the patched document after the save.
    ///
    /// When `save_changes` builds its batch, the session calls the command's
    /// [`on_before_save_changes`](CommandData::on_before_save_changes) (C#'s
    /// `ICommandData.OnBeforeSaveChanges`), for the crate's commands and custom ones alike.
    pub fn defer<C: CommandData + 'static>(&mut self, command: C) {
        self.defer_command(DeferredCommand::new(command));
    }

    /// Port of `DeferredCommandsCount`: the commands waiting for the next `save_changes`.
    pub fn deferred_commands_count(&self) -> usize {
        self.deferred_commands.len()
    }

    /// Port of `WaitForReplicationAfterSaveChanges`: every `save_changes` of this session
    /// waits until its changes reached other nodes (one replica, the conventions' timeout,
    /// failing on timeout, unless `configure` says otherwise).
    ///
    /// ```no_run
    /// # fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let mut session = store.open_session()?;
    /// session.advanced().wait_for_replication_after_save_changes(|o| o.majority(true));
    /// # Ok(()) }
    /// ```
    pub fn wait_for_replication_after_save_changes(
        &mut self,
        configure: impl FnOnce(ReplicationBatchOptions) -> ReplicationBatchOptions,
    ) {
        let timeout = self
            .conventions
            .wait_for_replication_after_save_changes_timeout();
        let options = configure(ReplicationBatchOptions::new(timeout));
        let batch = self.save_changes_options.take().unwrap_or_default();
        self.save_changes_options = Some(batch.with_replication(options));
    }

    /// Port of `WaitForIndexesAfterSaveChanges`: every `save_changes` of this session waits
    /// until the indexes processed its changes (the conventions' timeout, not failing on
    /// timeout, all affected indexes, unless `configure` says otherwise).
    pub fn wait_for_indexes_after_save_changes(
        &mut self,
        configure: impl FnOnce(IndexBatchOptions) -> IndexBatchOptions,
    ) {
        let timeout = self
            .conventions
            .wait_for_indexes_after_save_changes_timeout();
        let options = configure(IndexBatchOptions::new(timeout));
        let batch = self.save_changes_options.take().unwrap_or_default();
        self.save_changes_options = Some(batch.with_indexes(options));
    }
}

/// Requests.
impl AdvancedSessionOperations {
    /// Port of `LoadStartingWithAsync<T>`: the documents whose ids start with `id_prefix`,
    /// 25 at a time by default. Narrow the match with the builder, then `.await` it.
    pub fn load_starting_with<T: Document>(
        &mut self,
        id_prefix: impl Into<String>,
    ) -> LoadStartingWithBuilder<'_, T> {
        LoadStartingWithBuilder::new(self, id_prefix.into())
    }

    /// Port of `RefreshAsync(entity)`: reloads a tracked entity from the server, in place
    /// (every holder of the handle sees the server's version), discarding its unsaved
    /// changes. Fails if the document no longer exists, or with [`Error::EntityLocked`] if
    /// the entity is borrowed.
    pub async fn refresh<T: Document>(&mut self, doc: &Doc<T>) -> Result<()> {
        let id = self.refresh_id(doc)?;
        self.increment_request_count()?;
        let mut command = GetDocumentsCommand::new(id.clone());
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        let document = command
            .into_result()
            .and_then(|result| result.results.into_iter().next())
            .filter(|document| !document.is_null())
            .ok_or_else(|| no_longer_exists(&id))?;
        self.refresh_from(doc, document)
    }

    /// Port of `RefreshAsync(IEnumerable<T>)`: reloads several tracked entities in one
    /// request.
    pub async fn refresh_many<T: Document>(&mut self, docs: &[Doc<T>]) -> Result<()> {
        let mut ids = Vec::with_capacity(docs.len());
        for doc in docs {
            ids.push(self.refresh_id(doc)?);
        }
        if ids.is_empty() {
            return Ok(());
        }
        self.increment_request_count()?;
        let mut command = GetDocumentsCommand::with_ids(ids.iter().cloned())?;
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        let mut by_id: HashMap<String, Value> = HashMap::new();
        for document in command.into_result().map(|r| r.results).unwrap_or_default() {
            let Some(id) = document
                .get(metadata::KEY)
                .and_then(|m| m.get(metadata::ID))
                .and_then(Value::as_str)
            else {
                continue;
            };
            by_id.insert(id_key(id), document);
        }
        for (doc, id) in docs.iter().zip(&ids) {
            let document = by_id
                .remove(&id_key(id))
                .ok_or_else(|| no_longer_exists(id))?;
            self.refresh_from(doc, document)?;
        }
        Ok(())
    }

    fn refresh_id<T>(&self, doc: &Doc<T>) -> Result<String> {
        match self.documents_by_entity.get(&doc.key()) {
            Some(info) if !info.id.is_empty() => Ok(info.id.clone()),
            _ => Err(Error::invalid_operation(
                "Cannot refresh a transient instance",
            )),
        }
    }

    /// Port of `ExistsAsync`: whether a document with this id exists, without loading it.
    /// Answered without a request when the session tracks the id or knows it is missing; it
    /// doesn't count against the session's request limit (as in C#).
    pub async fn exists(&mut self, id: &str) -> Result<bool> {
        if id.is_empty() {
            return Err(Error::invalid_argument("id cannot be empty"));
        }
        if self.known_missing_ids.contains(&id_key(id)) {
            return Ok(false);
        }
        if self.tracked_key(id).is_some() {
            return Ok(true);
        }
        let mut command = HeadDocumentCommand::new(id, None);
        let executor = Arc::clone(&self.request_executor);
        executor
            .execute(&mut command, Some(&self.session_info))
            .await?;
        Ok(command.into_result().is_some())
    }

    /// Port of `ConditionalLoadAsync<T>`: loads the document only if its change vector
    /// differs from `change_vector` (the server answers `304 Not Modified` otherwise). For an
    /// id the session already holds, the tracked entity is returned without a request.
    pub async fn conditional_load<T: Document>(
        &mut self,
        id: &str,
        change_vector: &str,
    ) -> Result<ConditionalLoadResult<T>> {
        if id.is_empty() {
            return Err(Error::invalid_argument("id cannot be empty"));
        }
        if self.is_loaded(id) {
            let entity =
                super::loaders::LoadBuilder::<T>::new(self, id.to_owned(), Vec::new()).await?;
            let Some(entity) = entity else {
                return Ok(ConditionalLoadResult {
                    entity: None,
                    change_vector: None,
                });
            };
            let change_vector = self.change_vector_for(&entity)?;
            return Ok(ConditionalLoadResult {
                entity: Some(entity),
                change_vector,
            });
        }
        if change_vector.is_empty() {
            return Err(Error::invalid_operation(format!(
                "The requested document with id '{id}' is not loaded into the session and could not conditional load when change_vector is null or empty."
            )));
        }
        self.increment_request_count()?;
        let mut command = ConditionalGetDocumentsCommand::new(id, change_vector);
        let executor = Arc::clone(&self.request_executor);
        executor.execute(&mut command, None).await?;
        match command.status_code() {
            Some(StatusCode::NOT_MODIFIED) => {
                return Ok(ConditionalLoadResult {
                    entity: None,
                    change_vector: Some(change_vector.to_owned()),
                });
            }
            Some(StatusCode::NOT_FOUND) => {
                self.register_missing(id);
                return Ok(ConditionalLoadResult {
                    entity: None,
                    change_vector: None,
                });
            }
            _ => {}
        }
        let Some(result) = command.into_result() else {
            return Ok(ConditionalLoadResult {
                entity: None,
                change_vector: None,
            });
        };
        let Some(document) = result.results.into_iter().next().filter(|d| !d.is_null()) else {
            return Ok(ConditionalLoadResult {
                entity: None,
                change_vector: None,
            });
        };
        let entity = self.track_entity(document, false)?;
        Ok(ConditionalLoadResult {
            entity: Some(entity),
            change_vector: result.change_vector,
        })
    }
}

/// Session events: like the store's `on_…` methods, for this session only.
impl AdvancedSessionOperations {
    /// Port of `OnBeforeStore` on the session. See
    /// [`DocumentStore::on_before_store`].
    pub fn on_before_store(
        &mut self,
        handler: impl Fn(&mut BeforeStoreEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events.before_store.add(Arc::new(handler))
    }

    /// Port of `OnAfterSaveChanges` on the session.
    pub fn on_after_save_changes(
        &mut self,
        handler: impl Fn(&AfterSaveChangesEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events.after_save_changes.add(Arc::new(handler))
    }

    /// Port of `OnBeforeDelete` on the session.
    pub fn on_before_delete(
        &mut self,
        handler: impl Fn(&BeforeDeleteEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events.before_delete.add(Arc::new(handler))
    }

    /// Port of `OnBeforeQuery` on the session: runs before each query of this session is
    /// built and sent. See [`DocumentStore::on_before_query`].
    pub fn on_before_query(
        &mut self,
        handler: impl Fn(&mut BeforeQueryEvent<'_, '_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events.before_query.add(Arc::new(handler))
    }

    /// Port of `OnBeforeConversionToDocument` on the session.
    pub fn on_before_conversion_to_document(
        &mut self,
        handler: impl Fn(&BeforeConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events
            .before_conversion_to_document
            .add(Arc::new(handler))
    }

    /// Port of `OnAfterConversionToDocument` on the session.
    pub fn on_after_conversion_to_document(
        &mut self,
        handler: impl Fn(&mut AfterConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events
            .after_conversion_to_document
            .add(Arc::new(handler))
    }

    /// Port of `OnBeforeConversionToEntity` on the session.
    pub fn on_before_conversion_to_entity(
        &mut self,
        handler: impl Fn(&mut BeforeConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events
            .before_conversion_to_entity
            .add(Arc::new(handler))
    }

    /// Port of `OnSessionDisposing` on the session: runs when the session is dropped.
    pub fn on_session_disposing(
        &mut self,
        handler: impl Fn(&SessionDisposingEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events.session_disposing.add(Arc::new(handler))
    }

    /// Port of `OnAfterConversionToEntity` on the session.
    pub fn on_after_conversion_to_entity(
        &mut self,
        handler: impl Fn(&mut AfterConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.events
            .after_conversion_to_entity
            .add(Arc::new(handler))
    }
}

/// The names in a metadata array of names (`@counters`, `@timeseries`).
fn names_in(info: &DocumentInfo, key: &str) -> Option<Vec<String>> {
    let names = info.metadata.get(key)?.as_array()?;
    Some(
        names
            .iter()
            .filter_map(Value::as_str)
            .map(str::to_owned)
            .collect(),
    )
}

/// Port of `ThrowDocumentNoLongerExists` (`RefreshInternal`).
fn no_longer_exists(id: &str) -> Error {
    Error::invalid_operation(format!(
        "Document '{id}' no longer exists and was probably deleted"
    ))
}
