//! Port of `Raven.Client/Documents/Session/AsyncDocumentSession.cs` (and its sync twin
//! `DocumentSession.cs`): the session's public API, and `DocumentStore.OpenAsyncSession`.

use super::doc::Doc;
use super::document::Document;
use super::document_info::ConcurrencyCheckMode;
use super::events::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeQueryEvent, BeforeStoreEvent, SessionCreatedEvent, SessionDisposingEvent,
};
use super::loaders::{LoadBuilder, LoadManyBuilder, MultiLoaderWithInclude};
use super::operations::batch_operation::BatchOperation;
use super::tracked_entities_holder::TrackedEntitiesHolder;
use super::{
    AdvancedSessionOperations, OptimisticConcurrencyMode, SessionInfo, SessionOptions,
    ShardedBatchBehavior,
};
use crate::DocumentStore;
use crate::documents::commands::batches::{BatchOptions, ShardedBatchOptions};
use crate::documents::events::EventRegistration;
use crate::documents::identity::GenerateEntityIdOnTheClient;
use crate::exceptions::{Error, Result};
use crate::http::RavenCommand;
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Arc;

/// Port of `AsyncDocumentSession` (`IAsyncDocumentSession`): a unit of work against one
/// database.
///
/// A session loads documents into entities it tracks ([`Doc`] handles), records new and
/// deleted entities, and writes every change in one transactional batch when
/// [`save_changes`](Self::save_changes) is called. Loading the same id twice returns the same
/// handle without a second request. Sessions are cheap and meant to be short-lived: open one
/// per unit of work (a web request, a message).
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
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.store(User { id: None, name: "John".into() }).await?; // users/1-A
/// session.save_changes().await?;
///
/// let loaded = session.load::<User>("users/1-A").await?; // no request: already tracked
/// assert!(loaded.is_some_and(|l| l.ptr_eq(&user)));
/// # Ok(()) }
/// ```
///
/// The session is `Send`: its futures can run on any tokio worker. It is not meant to be
/// shared between tasks (its methods take `&mut self`); the handles it returns can be.
pub struct DocumentSession {
    pub(crate) advanced: AdvancedSessionOperations,
}

impl fmt::Debug for DocumentSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DocumentSession")
            .field("database", &self.advanced.database)
            .field("no_tracking", &self.advanced.no_tracking)
            .field("tracked_entities", &self.advanced.tracked_count())
            .field("number_of_requests", &self.advanced.number_of_requests)
            .finish_non_exhaustive()
    }
}

impl Drop for DocumentSession {
    fn drop(&mut self) {
        let handlers = self.advanced.events.session_disposing.snapshot();
        if handlers.is_empty() {
            return;
        }
        let event = SessionDisposingEvent { session: self };
        for handler in handlers {
            handler(&event);
        }
    }
}

/// Opening sessions.
impl DocumentStore {
    /// Port of `OpenAsyncSession()`: a session on the store's default database.
    ///
    /// Fails if the store has no default database or was closed.
    pub fn open_session(&self) -> Result<DocumentSession> {
        self.open_session_with(SessionOptions::new())
    }

    /// Port of `OpenAsyncSession(SessionOptions)`.
    ///
    /// ```no_run
    /// use ravendb_client::documents::session::SessionOptions;
    ///
    /// # fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
    /// let session = store.open_session_with(SessionOptions::new().database("Northwind").no_tracking(true))?;
    /// # Ok(()) }
    /// ```
    pub fn open_session_with(&self, options: SessionOptions) -> Result<DocumentSession> {
        options.validate()?;
        let database = match options
            .database
            .clone()
            .or_else(|| self.database().map(str::to_owned))
        {
            Some(database) if !database.trim().is_empty() => database,
            _ => {
                return Err(Error::invalid_operation(
                    "Cannot open a Session without specifying a name of a database to operate on. Database name can be passed as an argument when Session is being opened or default database can be defined using the store builder's database().",
                ));
            }
        };
        if self.is_closed() {
            return Err(Error::invalid_operation(
                "The document store has already been disposed and cannot be used",
            ));
        }
        let request_executor = match &options.request_executor {
            Some(executor) => Arc::clone(executor),
            None => self.request_executor(Some(&database))?,
        };
        let conventions = request_executor.conventions().clone();
        // Port of the 7.2 constructor: the session's mode, else the conventions'.
        let optimistic_concurrency_mode = options
            .optimistic_concurrency_mode
            .unwrap_or(conventions.optimistic_concurrency_mode());
        if options.no_tracking && optimistic_concurrency_mode != OptimisticConcurrencyMode::None {
            return Err(Error::invalid_operation(format!(
                "optimistic_concurrency_mode cannot be set to {optimistic_concurrency_mode} when no_tracking is true."
            )));
        }
        let session_info = SessionInfo::for_session(
            &conventions,
            &database,
            options.no_caching,
            self.last_transaction_index(&database),
        );
        let sharded_behavior = options
            .sharded_batch_behavior
            .unwrap_or_else(|| conventions.sharding_batch_behavior());
        let save_changes_options = (sharded_behavior != ShardedBatchBehavior::Default)
            .then(|| BatchOptions::new().with_sharding(ShardedBatchOptions::new(sharded_behavior)));
        let mut session = DocumentSession {
            advanced: AdvancedSessionOperations {
                store: self.clone(),
                generate_entity_id_on_the_client: GenerateEntityIdOnTheClient::new(
                    conventions.clone(),
                    &database,
                ),
                database,
                request_executor,
                session_info,
                no_tracking: options.no_tracking,
                transaction_mode: options.transaction_mode,
                // C#'s OpenSession() and OpenSession(database) copy the convention into
                // the options; here every session without its own value takes it.
                disable_atomic_document_writes_in_cluster_wide_transaction: options
                    .disable_atomic_document_writes_in_cluster_wide_transaction
                    .or_else(|| {
                        self.conventions()
                            .disable_atomic_document_writes_in_cluster_wide_transaction()
                    }),
                optimistic_concurrency_mode,
                use_optimistic_concurrency_was_set: false,
                optimistic_concurrency_mode_was_set: options.optimistic_concurrency_mode.is_some(),
                tracked_entities_holder: TrackedEntitiesHolder::new(
                    optimistic_concurrency_mode == OptimisticConcurrencyMode::WritesAndReads,
                ),
                max_number_of_requests_per_session: conventions
                    .max_number_of_requests_per_session(),
                number_of_requests: 0,
                change_tracking: options
                    .change_tracking
                    .unwrap_or(conventions.change_tracking()),
                conventions,
                documents_by_entity: HashMap::new(),
                documents_by_id: HashMap::new(),
                included_documents_by_id: HashMap::new(),
                known_missing_ids: HashSet::new(),
                deferred_commands: Vec::new(),
                deferred_commands_dictionary: HashMap::new(),
                ids_for_creating_forced_revisions: HashMap::new(),
                save_changes_options,
                events: self.session_events().session.copy(),
                seq: 0,
                pending_lazy_operations: Vec::new(),
                instance_id: super::lazy::next_session_instance_id(),
                counters_by_doc_id: Default::default(),
                time_series_by_doc_id: Default::default(),
                included_revisions: Default::default(),
                cluster_session: Default::default(),
                patch_values_count: 0,
                patch_custom_count: 0,
                external_state: HashMap::new(),
            },
        };
        for handler in self.session_events().session_created.snapshot() {
            handler(&mut SessionCreatedEvent {
                session: &mut session,
            });
        }
        Ok(session)
    }

    /// Port of `OnBeforeStore`: runs before `save_changes` writes an entity, in every session
    /// opened afterwards. The closure may change the entity and its metadata.
    ///
    /// ```no_run
    /// # use ravendb_client::Document;
    /// # use serde::{Deserialize, Serialize};
    /// # #[derive(Serialize, Deserialize, Document)]
    /// # struct Order { #[serde(default)] id: Option<String>, updated_by: String }
    /// # fn demo(store: ravendb_client::DocumentStore) {
    /// store.on_before_store(|event| {
    ///     if let Some(order) = event.entity_mut::<Order>() {
    ///         order.updated_by = "system".to_owned();
    ///     }
    /// });
    /// # }
    /// ```
    pub fn on_before_store(
        &self,
        handler: impl Fn(&mut BeforeStoreEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .before_store
            .add(Arc::new(handler))
    }

    /// Port of `OnAfterSaveChanges`: runs for each document `save_changes` wrote, in every
    /// session opened afterwards.
    pub fn on_after_save_changes(
        &self,
        handler: impl Fn(&AfterSaveChangesEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .after_save_changes
            .add(Arc::new(handler))
    }

    /// Port of `OnBeforeDelete`: runs before `save_changes` deletes a document, in every
    /// session opened afterwards.
    pub fn on_before_delete(
        &self,
        handler: impl Fn(&BeforeDeleteEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .before_delete
            .add(Arc::new(handler))
    }

    /// Port of `OnBeforeQuery`: runs before a query is built and sent, in every session
    /// opened afterwards. The closure sees the session and may change the query through
    /// its [`query_customization`](BeforeQueryEvent::query_customization).
    ///
    /// ```no_run
    /// # fn demo(store: ravendb_client::DocumentStore) {
    /// // Every query of this store waits for its index to catch up.
    /// store.on_before_query(|event| {
    ///     event.query_customization().wait_for_non_stale_results(None);
    /// });
    /// # }
    /// ```
    ///
    /// [`BeforeQueryEvent`] lists the queries that raise the event.
    pub fn on_before_query(
        &self,
        handler: impl Fn(&mut BeforeQueryEvent<'_, '_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .before_query
            .add(Arc::new(handler))
    }

    /// Port of `OnBeforeConversionToDocument`, for every session opened afterwards.
    pub fn on_before_conversion_to_document(
        &self,
        handler: impl Fn(&BeforeConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .before_conversion_to_document
            .add(Arc::new(handler))
    }

    /// Port of `OnAfterConversionToDocument`, for every session opened afterwards.
    pub fn on_after_conversion_to_document(
        &self,
        handler: impl Fn(&mut AfterConversionToDocumentEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .after_conversion_to_document
            .add(Arc::new(handler))
    }

    /// Port of `OnBeforeConversionToEntity`, for every session opened afterwards.
    pub fn on_before_conversion_to_entity(
        &self,
        handler: impl Fn(&mut BeforeConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .before_conversion_to_entity
            .add(Arc::new(handler))
    }

    /// Port of `OnAfterConversionToEntity`, for every session opened afterwards.
    pub fn on_after_conversion_to_entity(
        &self,
        handler: impl Fn(&mut AfterConversionToEntityEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .after_conversion_to_entity
            .add(Arc::new(handler))
    }

    /// Port of `OnSessionCreated`: runs for every session this store opens, before
    /// `open_session` returns it.
    pub fn on_session_created(
        &self,
        handler: impl Fn(&mut SessionCreatedEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events().session_created.add(Arc::new(handler))
    }

    /// Port of `OnSessionDisposing`: runs when a session opened afterwards is dropped.
    pub fn on_session_disposing(
        &self,
        handler: impl Fn(&SessionDisposingEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
            .session
            .session_disposing
            .add(Arc::new(handler))
    }
}

impl DocumentSession {
    /// Port of `Advanced`: the operations most code doesn't need (evict, refresh, metadata,
    /// change tracking, deferred commands, session events, …).
    pub fn advanced(&mut self) -> &mut AdvancedSessionOperations {
        &mut self.advanced
    }

    /// Port of `LoadAsync<T>(string id)`: the entity with this id, or `None` if there is no
    /// such document. Returns a builder: add [`include`](LoadBuilder::include) paths to fetch
    /// related documents in the same request, then `.await` it.
    ///
    /// An id the session already tracks (or knows is missing) is answered without a
    /// request. Loading an id the session tracks as another type fails with
    /// [`Error::TypeMismatch`].
    pub fn load<T: Document>(&mut self, id: impl Into<String>) -> LoadBuilder<'_, T> {
        LoadBuilder::new(&mut self.advanced, id.into(), Vec::new())
    }

    /// Port of `LoadAsync<T>(IEnumerable<string> ids)`: the entities with these ids, in one
    /// request, by id (`None` for missing documents).
    pub fn load_many<T, I, S>(&mut self, ids: I) -> LoadManyBuilder<'_, T>
    where
        T: Document,
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        LoadManyBuilder::new(
            &mut self.advanced,
            ids.into_iter().map(Into::into).collect(),
            Vec::new(),
        )
    }

    /// Port of `Include(path)`: starts a load that also fetches the documents `path` points
    /// to (C#'s `MultiLoaderWithInclude`).
    pub fn include(&mut self, path: impl Into<String>) -> MultiLoaderWithInclude<'_> {
        MultiLoaderWithInclude::new(&mut self.advanced, path.into())
    }

    /// Port of `StoreAsync(object entity)`: tracks a new entity, so the next `save_changes`
    /// writes it.
    ///
    /// The id is the entity's identity field, if set; otherwise one is generated with the
    /// conventions (HiLo by default, such as `users/1-A`, which needs a request now and then)
    /// and written into the field. Entities whose type has no collection get an id from the
    /// server on save. Returns the handle; [`Doc::id`] gives the id.
    pub async fn store<T: Document>(&mut self, mut entity: T) -> Result<Doc<T>> {
        let advanced = &mut self.advanced;
        if advanced.no_tracking {
            return Err(Error::invalid_operation(
                "Cannot store entity. Entity tracking is disabled in this session.",
            ));
        }
        let generator = advanced.generate_entity_id_on_the_client.clone();
        let has_id = generator.try_get_id_from_instance(&entity).is_some();
        let id = generator
            .generate_document_id_for_storage(&mut entity)
            .await?
            .unwrap_or_default();
        let mode = if has_id {
            ConcurrencyCheckMode::Auto
        } else {
            ConcurrencyCheckMode::Forced
        };
        advanced.store_internal(entity, id, None, mode)
    }

    /// Port of `StoreAsync(object entity, string id)`: tracks a new entity under `id`. An
    /// id ending with `/` (`users/`) or `|` (`users|`), or an empty one, is completed by the
    /// server on save; the handle learns the final id then.
    pub fn store_with_id<T: Document>(
        &mut self,
        entity: T,
        id: impl Into<String>,
    ) -> Result<Doc<T>> {
        self.advanced
            .store_internal(entity, id.into(), None, ConcurrencyCheckMode::Auto)
    }

    /// Port of `StoreAsync(object entity, string changeVector, string id)`: tracks a new
    /// entity under `id`, saved only if the stored document has this change vector (with
    /// `None`, the concurrency check is turned off for the entity, even with optimistic
    /// concurrency on).
    pub fn store_with_change_vector<T: Document>(
        &mut self,
        entity: T,
        id: impl Into<String>,
        change_vector: Option<&str>,
    ) -> Result<Doc<T>> {
        let mode = match change_vector {
            Some(_) => ConcurrencyCheckMode::Forced,
            None => ConcurrencyCheckMode::Disabled,
        };
        self.advanced
            .store_internal(entity, id.into(), change_vector.map(str::to_owned), mode)
    }

    /// Port of `Delete<T>(T entity)`: marks a tracked entity for deletion by the next
    /// `save_changes`. Loading its id afterwards returns `None` without a request.
    pub fn delete<T>(&mut self, doc: &Doc<T>) -> Result<()> {
        self.advanced.delete_entity(doc)
    }

    /// Port of `Delete(string id)`: deletes the document with this id on the next
    /// `save_changes`, whether or not the session loaded it. Fails for a tracked entity with
    /// unsaved changes (use [`delete`](Self::delete)).
    pub fn delete_by_id(&mut self, id: &str) -> Result<()> {
        self.advanced.delete_by_id_internal(id, None)
    }

    /// Port of `Delete(string id, string expectedChangeVector)`: like
    /// [`delete_by_id`](Self::delete_by_id), failing with [`Error::Concurrency`] on save
    /// unless the stored document has this change vector.
    pub fn delete_by_id_with_change_vector(
        &mut self,
        id: &str,
        expected_change_vector: &str,
    ) -> Result<()> {
        self.advanced
            .delete_by_id_internal(id, Some(expected_change_vector))
    }

    /// Port of `SaveChangesAsync`: writes every change of the session in one transactional
    /// batch (new and changed entities, deletions, deferred commands), then updates the
    /// session (change vectors, generated ids, snapshots). Does nothing when nothing changed.
    ///
    /// On failure ([`Error::Concurrency`], a network error, …) the session keeps its changes,
    /// so the call can be retried. Don't hold a [`Doc`] guard across this call: the session
    /// reports [`Error::EntityLocked`] when it can't read an entity it has to save.
    pub async fn save_changes(&mut self) -> Result<()> {
        self.advanced.save_changes_internal().await
    }
}

impl AdvancedSessionOperations {
    /// Port of `SaveChangesAsync`'s body.
    pub(crate) async fn save_changes_internal(&mut self) -> Result<()> {
        let mut operation = BatchOperation::new();
        let Some(mut command) = operation.create_request(self)? else {
            return Ok(());
        };
        if self.no_tracking {
            operation.restore(self);
            return Err(Error::invalid_operation(
                "Cannot execute save_changes when entity tracking is disabled in session.",
            ));
        }
        let executor = Arc::clone(&self.request_executor);
        if let Err(error) = executor
            .execute(&mut command, Some(&self.session_info))
            .await
        {
            operation.restore(self);
            return Err(error);
        }
        let result = command.into_result();
        self.update_session_after_save_changes(result.transaction_index);
        operation.set_result(self, result)
    }

    /// Port of `UpdateSessionAfterSaveChanges`.
    fn update_session_after_save_changes(&mut self, transaction_index: Option<i64>) {
        self.store
            .set_last_transaction_index(&self.database, transaction_index);
        self.session_info
            .set_last_cluster_transaction_index(transaction_index);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::session::TransactionMode;

    fn assert_send<T: Send>(_: &T) {}
    fn assert_send_sync<T: Send + Sync>() {}

    #[derive(serde::Serialize, serde::Deserialize, crate::Document)]
    struct User {
        #[serde(default)]
        id: Option<String>,
    }

    #[test]
    fn sessions_and_their_futures_are_send() {
        assert_send_sync::<DocumentSession>();
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store");
        let mut session = store.open_session().expect("session");
        assert_send(&session.save_changes());
        assert_send(&session.store(User { id: None }));
        assert_send(&std::future::IntoFuture::into_future(
            session.load::<User>("users/1"),
        ));
        assert_send(&std::future::IntoFuture::into_future(
            session.load_many::<User, _, _>(["users/1"]),
        ));
        assert_send(&std::future::IntoFuture::into_future(
            session.advanced().load_starting_with::<User>("users/"),
        ));
        assert_send(
            &session
                .advanced()
                .refresh(&Doc::new(User { id: None }, None)),
        );
        assert_send(
            &session
                .advanced()
                .conditional_load::<User>("users/1", "A:1"),
        );
        assert_send(&session.advanced().exists("users/1"));
        assert!(format!("{session:?}").contains("db"));
    }

    #[test]
    fn a_database_is_required() {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .initialize()
            .expect("store");
        let error = store.open_session().expect_err("no database");
        assert!(error.to_string().contains("database"));
        let session = store
            .open_session_with(SessionOptions::new().database("other"))
            .expect("explicit database");
        assert_eq!(session.advanced.database, "other");
    }

    #[test]
    fn sessions_take_the_atomic_writes_convention() {
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .conventions(
                crate::DocumentConventions::builder()
                    .disable_atomic_document_writes_in_cluster_wide_transaction(true)
                    .build()
                    .expect("conventions"),
            )
            .initialize()
            .expect("store");
        let disabled = |session: &DocumentSession| {
            session
                .advanced
                .disable_atomic_document_writes_in_cluster_wide_transaction
        };
        assert_eq!(
            disabled(&store.open_session().expect("session")),
            Some(true)
        );
        let session = store
            .open_session_with(SessionOptions::new().database("other"))
            .expect("session");
        assert_eq!(disabled(&session), Some(true));
        let session = store
            .open_session_with(
                SessionOptions::new()
                    .disable_atomic_document_writes_in_cluster_wide_transaction(false),
            )
            .expect("session");
        assert_eq!(disabled(&session), Some(false));
        let plain = offline_store();
        assert_eq!(disabled(&plain.open_session().expect("session")), None);
    }

    #[test]
    fn sessions_take_the_sharding_batch_behavior_convention() {
        let behavior = |session: &DocumentSession| {
            session
                .advanced
                .save_changes_options
                .as_ref()
                .and_then(|o| o.sharded_options.as_ref())
                .map(|o| o.batch_behavior)
        };
        assert_eq!(
            behavior(&offline_store().open_session().expect("session")),
            None
        );
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .conventions(
                crate::DocumentConventions::builder()
                    .sharding_batch_behavior(ShardedBatchBehavior::TransactionalSingleBucketOnly)
                    .build()
                    .expect("conventions"),
            )
            .initialize()
            .expect("store");
        assert_eq!(
            behavior(&store.open_session().expect("session")),
            Some(ShardedBatchBehavior::TransactionalSingleBucketOnly)
        );
        let session = store
            .open_session_with(
                SessionOptions::new()
                    .sharded_batch_behavior(ShardedBatchBehavior::NonTransactionalMultiBucket),
            )
            .expect("session");
        assert_eq!(
            behavior(&session),
            Some(ShardedBatchBehavior::NonTransactionalMultiBucket),
            "the session's own value wins"
        );
    }

    // The tests below exercise the session's client-side rules: each fails before a request
    // is sent, so the store points at a closed port.

    #[derive(Debug, Default, serde::Serialize, serde::Deserialize, crate::Document)]
    #[serde(rename_all = "PascalCase")]
    struct Item {
        #[serde(default)]
        id: Option<String>,
        #[serde(default)]
        name: String,
    }

    fn offline_store() -> DocumentStore {
        DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .initialize()
            .expect("store")
    }

    fn item(name: &str) -> Item {
        Item {
            id: None,
            name: name.to_owned(),
        }
    }

    #[test]
    fn stored_entities_are_tracked_until_saved() {
        let store = offline_store();
        let mut session = store.open_session().expect("session");
        let first = session.store_with_id(item("a"), "items/1").expect("stored");
        assert_eq!(first.id().as_deref(), Some("items/1"));
        assert_eq!(first.read().id.as_deref(), Some("items/1"));

        let advanced = session.advanced();
        assert!(advanced.is_loaded("ITEMS/1"));
        assert!(advanced.has_changes());
        assert!(advanced.has_changed(&first));
        assert_eq!(
            advanced.what_changed_for(&first).expect("changes")[0].change,
            super::super::ChangeType::DocumentAdded
        );
        assert_eq!(advanced.get_document_id(&first).as_deref(), Some("items/1"));
        assert_eq!(advanced.change_vector_for(&first).expect("tracked"), None);

        // Another entity under the same id is rejected; server-generated ids never clash.
        let error = session
            .store_with_id(item("b"), "items/1")
            .expect_err("not unique");
        assert!(matches!(error, Error::NonUniqueObject { .. }), "{error}");
        let pending_a = session.store_with_id(item("c"), "items/").expect("stored");
        let pending_b = session.store_with_id(item("d"), "items|").expect("stored");
        assert_eq!(pending_a.id(), None);
        assert_eq!(pending_b.id(), None);

        session.advanced().evict(&first);
        assert!(!session.advanced().is_loaded("items/1"));
        assert!(!session.advanced().has_changed(&first));
        session.advanced().clear();
        assert!(!session.advanced().has_changes());
    }

    #[test]
    fn deferred_commands_conflict_with_session_changes() {
        use crate::documents::commands::batches::PatchCommandData;
        use crate::documents::operations::PatchRequest;

        let store = offline_store();
        let mut session = store.open_session().expect("session");
        session.advanced().defer(PatchCommandData::new(
            "items/1",
            None,
            PatchRequest::new("this.Name = 'x'"),
        ));
        assert_eq!(session.advanced().deferred_commands_count(), 1);
        let error = session
            .store_with_id(item("a"), "items/1")
            .expect_err("deferred command");
        assert!(error.to_string().contains("deferred command"), "{error}");
        assert!(session.advanced().has_changes());
    }

    #[tokio::test]
    async fn deleted_entities_cannot_take_part_in_deferred_commands() {
        use crate::documents::commands::batches::PatchCommandData;
        use crate::documents::operations::PatchRequest;

        let store = offline_store();
        let mut session = store.open_session().expect("session");
        let entity = session.store_with_id(item("a"), "items/1").expect("stored");
        session.delete(&entity).expect("tracked");
        session.advanced().defer(PatchCommandData::new(
            "items/1",
            None,
            PatchRequest::new("this.Name = 'x'"),
        ));
        let error = session.save_changes().await.expect_err("conflict");
        assert!(
            error
                .to_string()
                .contains("has been deleted by the session"),
            "{error}"
        );
        // Nothing was sent: the session still has both changes.
        assert_eq!(session.advanced().number_of_requests(), 0);
        assert_eq!(session.advanced().deferred_commands_count(), 1);
    }

    /// A custom command with an `on_before_save_changes`: it records what it saw of the
    /// session, and fails when told to.
    #[derive(Debug)]
    struct Probe {
        id: String,
        loaded: Option<bool>,
        deferred_while_running: usize,
        calls: usize,
        fail: bool,
    }

    impl Probe {
        fn new(id: &str, fail: bool) -> Self {
            Self {
                id: id.to_owned(),
                loaded: None,
                deferred_while_running: 0,
                calls: 0,
                fail,
            }
        }
    }

    impl crate::documents::commands::batches::CommandData for Probe {
        fn id(&self) -> Option<&str> {
            Some(&self.id)
        }

        fn command_type(&self) -> crate::documents::commands::batches::CommandType {
            crate::documents::commands::batches::CommandType::Unknown("Probe".to_owned())
        }

        fn to_json(
            &self,
            _conventions: &crate::documents::conventions::DocumentConventions,
        ) -> Result<Box<serde_json::value::RawValue>> {
            let json = serde_json::json!({
                "Id": self.id,
                "Loaded": self.loaded,
                "Deferred": self.deferred_while_running,
                "Calls": self.calls,
            });
            serde_json::value::to_raw_value(&json).map_err(|e| Error::serialization("probe", e))
        }

        fn on_before_save_changes(&mut self, session: &AdvancedSessionOperations) -> Result<()> {
            self.calls += 1;
            self.loaded = Some(session.is_loaded(&self.id));
            self.deferred_while_running = session.deferred_commands_count();
            if self.fail {
                return Err(Error::invalid_operation("the probe refuses"));
            }
            Ok(())
        }
    }

    fn batch_json(session: &mut DocumentSession) -> Vec<serde_json::Value> {
        let data = session
            .advanced
            .prepare_for_save_changes()
            .expect("prepared");
        let conventions = session.advanced.conventions.clone();
        let json = data
            .deferred_commands
            .iter()
            .map(|command| {
                serde_json::from_str(command.to_json(&conventions).expect("json").get())
                    .expect("valid")
            })
            .collect();
        session.advanced.restore_after_failed_save(&data);
        json
    }

    #[test]
    fn deferred_commands_run_on_before_save_changes() {
        use crate::documents::commands::batches::{
            DeleteCommandData, DeletePrefixedCommandData, JsonPatchCommandData, JsonPatchDocument,
            PatchCommandData,
        };
        use crate::documents::operations::PatchRequest;
        use std::sync::Mutex;

        let store = offline_store();
        let deleted = Arc::new(Mutex::new(Vec::new()));
        let seen = Arc::clone(&deleted);
        let _before_delete = store.on_before_delete(move |event| {
            assert!(event.entity::<Item>().is_none() && event.metadata().is_none());
            seen.lock().unwrap().push(event.document_id().to_owned());
        });
        let mut session = store.open_session().expect("session");
        // The session holds items/1 and items/3 (from an include, say), not items/2.
        for id in ["items/1", "items/3"] {
            session
                .advanced
                .included_documents_by_id
                .insert(id.to_owned(), serde_json::json!({ "Name": "x" }));
        }
        let patch = || PatchRequest::new("this.Name = 'y'");
        let advanced = session.advanced();
        advanced.defer(PatchCommandData::new("items/1", None, patch()));
        advanced.defer(PatchCommandData::new("items/2", None, patch()));
        advanced.defer(JsonPatchCommandData::new(
            "items/3",
            JsonPatchDocument::new().remove("/Name"),
        ));
        advanced.defer(JsonPatchCommandData::new(
            "items/4",
            JsonPatchDocument::new().remove("/Name"),
        ));
        advanced.defer(DeleteCommandData::new("items/5", None));
        advanced.defer(DeletePrefixedCommandData::new("old/"));
        advanced.defer(Probe::new("items/1", false));
        advanced.defer(Probe::new("items/9", false));

        let json = batch_json(&mut session);
        // PatchCommandData and JsonPatchCommandData: ReturnDocument = session.IsLoaded(Id).
        assert_eq!(json[0]["ReturnDocument"], true);
        assert!(json[1].get("ReturnDocument").is_none(), "{}", json[1]);
        assert_eq!(json[2]["ReturnDocument"], true);
        assert_eq!(json[3]["ReturnDocument"], false);
        // DeleteCommandData (and the prefixed delete that inherits it): OnBeforeDelete.
        assert_eq!(*deleted.lock().unwrap(), ["items/5", "old/"]);
        // A custom command sees the session, with every deferred command still counted,
        // and what it changed in itself is what the batch sends.
        assert_eq!(
            json[6],
            serde_json::json!({ "Id": "items/1", "Loaded": true, "Deferred": 8, "Calls": 1 })
        );
        assert_eq!(
            json[7],
            serde_json::json!({ "Id": "items/9", "Loaded": false, "Deferred": 8, "Calls": 1 })
        );

        // The session keeps its commands for a retry, which runs the hooks again on the
        // same commands: the session state they see may have changed.
        session.advanced.included_documents_by_id.remove("items/1");
        assert_eq!(session.advanced().deferred_commands_count(), 8);
        let json = batch_json(&mut session);
        assert!(json[0].get("ReturnDocument").is_none(), "{}", json[0]);
        assert_eq!(json[6]["Loaded"], false);
        assert_eq!(json[6]["Calls"], 2);
        assert_eq!(deleted.lock().unwrap().len(), 4);
    }

    #[tokio::test]
    async fn a_failing_on_before_save_changes_stops_the_save() {
        let store = offline_store();
        let mut session = store.open_session().expect("session");
        let entity = session.store_with_id(item("a"), "items/1").expect("stored");
        session.advanced().defer(Probe::new("items/2", true));
        let error = session.save_changes().await.expect_err("refused");
        assert!(error.to_string().contains("the probe refuses"), "{error}");
        // Nothing was sent, and the session still has the entity's change and the command.
        assert_eq!(session.advanced().number_of_requests(), 0);
        assert_eq!(session.advanced().deferred_commands_count(), 1);
        assert!(session.advanced().has_changed(&entity));
    }

    #[tokio::test]
    async fn untracked_handles_and_changed_entities_are_rejected() {
        let store = offline_store();
        let mut session = store.open_session().expect("session");
        let stranger = Doc::new(item("x"), Some("items/9".to_owned()));
        assert!(session.delete(&stranger).is_err());
        assert!(session.advanced().metadata_for(&stranger).is_err());
        assert!(!session.advanced().has_changed(&stranger));
        let error = session
            .advanced()
            .refresh(&stranger)
            .await
            .expect_err("untracked");
        assert!(error.to_string().contains("transient"), "{error}");

        let tracked = session.store_with_id(item("a"), "items/1").expect("stored");
        let error = session.delete_by_id("items/1").expect_err("changed");
        assert!(error.to_string().contains("delete(&doc)"), "{error}");
        assert!(tracked.with(|i| i.name == "a"));
    }

    #[tokio::test]
    async fn the_request_limit_is_enforced_before_sending() {
        let store = offline_store();
        let mut session = store.open_session().expect("session");
        session.advanced().set_max_number_of_requests_per_session(0);
        session.store_with_id(item("a"), "items/1").expect("stored");
        let error = session.save_changes().await.expect_err("limit");
        assert!(
            error.to_string().contains("maximum number of requests (0)"),
            "{error}"
        );
        assert!(session.advanced().has_changes(), "the change is kept");
    }

    #[tokio::test]
    #[expect(
        clippy::await_holding_lock,
        reason = "the test holds a guard across save_changes on purpose"
    )]
    async fn locked_entities_are_reported_not_waited_for() {
        let store = offline_store();
        let mut session = store.open_session().expect("session");
        let entity = session.store_with_id(item("a"), "items/1").expect("stored");
        let guard = entity.write();
        let error = session.save_changes().await.expect_err("locked");
        assert!(
            matches!(error, Error::EntityLocked { ref id, .. } if id == "items/1"),
            "{error}"
        );
        drop(guard);
        assert_eq!(session.advanced().number_of_requests(), 0);
    }

    #[tokio::test]
    async fn cluster_transactions_reject_what_they_dont_support() {
        use crate::documents::commands::batches::PatchCommandData;
        use crate::documents::operations::PatchRequest;

        let store = offline_store();
        let mut session = store
            .open_session_with(SessionOptions::new().transaction_mode(TransactionMode::ClusterWide))
            .expect("session");
        session.advanced().defer(PatchCommandData::new(
            "items/1",
            None,
            PatchRequest::new("this.Name = 'x'"),
        ));
        let error = session.save_changes().await.expect_err("patch");
        assert!(
            error
                .to_string()
                .contains("not supported in a cluster session"),
            "{error}"
        );
        session.advanced().clear();

        session
            .store_with_change_vector(item("a"), "items/1", Some("A:1-x"))
            .expect("stored");
        let error = session.save_changes().await.expect_err("change vector");
        assert!(
            error
                .to_string()
                .contains("Optimistic concurrency for 'items/1'"),
            "{error}"
        );
        session.advanced().clear();

        session
            .advanced()
            .set_optimistic_concurrency_mode(OptimisticConcurrencyMode::Writes)
            .expect("mode");
        session.store_with_id(item("a"), "items/2").expect("stored");
        let error = session.save_changes().await.expect_err("mode");
        assert!(matches!(error, Error::NotSupported { .. }), "{error}");
        assert!(
            error
                .to_string()
                .starts_with("optimistic_concurrency_mode is not supported"),
            "{error}"
        );
        session.advanced().clear();

        // 7.2: a registered concurrency check can't be sent in a cluster transaction (Node.js
        // OptimisticConcurrencyModeTest "isNotSupportedInAClusterWideSession").
        let mut session = store
            .open_session_with(SessionOptions::new().transaction_mode(TransactionMode::ClusterWide))
            .expect("session");
        session
            .advanced()
            .register_for_concurrency_check("docs/watched", Some("A:1-aaaaaaaaaaaaaaaaaaaaaa"))
            .expect("registered");
        let error = session.save_changes().await.expect_err("registered");
        assert!(matches!(error, Error::NotSupported { .. }), "{error}");
        assert!(
            error.to_string().contains("register_for_concurrency_check"),
            "{error}"
        );
        assert_eq!(session.advanced().number_of_requests(), 0);
    }

    #[tokio::test]
    async fn no_tracking_sessions_store_nothing() {
        let store = offline_store();
        let mut session = store
            .open_session_with(SessionOptions::new().no_tracking(true))
            .expect("session");
        assert!(matches!(
            session.store(item("a")).await,
            Err(Error::InvalidOperation { .. })
        ));
        assert!(session.store_with_id(item("a"), "items/1").is_err());
        let include = session.load::<Item>("items/1").include("Other").await;
        assert!(include.is_err(), "includes are rejected without tracking");
        session.save_changes().await.expect("nothing to save");
    }

    #[test]
    fn store_identifier_names_the_store_and_the_database() {
        // C#: `_documentStore.Identifier + ";" + DatabaseName`.
        let store = offline_store();
        let mut session = store.open_session().expect("session");
        assert_eq!(
            session.advanced().store_identifier(),
            "http://127.0.0.1:1 (DB: db);db"
        );
        let mut session = store
            .open_session_with(SessionOptions::new().database("other"))
            .expect("session");
        assert_eq!(
            session.advanced().store_identifier(),
            "http://127.0.0.1:1 (DB: db);other"
        );
        let store = DocumentStore::builder()
            .urls(["http://127.0.0.1:1"])
            .database("db")
            .identifier("mine")
            .initialize()
            .expect("store");
        let mut session = store.open_session().expect("session");
        assert_eq!(session.advanced().store_identifier(), "mine;db");
    }

    #[test]
    fn session_events_are_copied_from_the_store_and_unregister() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let store = offline_store();
        let created = Arc::new(AtomicUsize::new(0));
        let disposed = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&created);
        let on_created = store.on_session_created(move |event| {
            counter.fetch_add(1, Ordering::SeqCst);
            event
                .session()
                .advanced()
                .set_max_number_of_requests_per_session(7);
        });
        let counter = Arc::clone(&disposed);
        let _on_disposed = store.on_session_disposing(move |event| {
            assert_eq!(event.session().advanced.database, "db");
            counter.fetch_add(1, Ordering::SeqCst);
        });
        let _before_store = store.on_before_store(|_| {});
        {
            let mut session = store.open_session().expect("session");
            assert_eq!(session.advanced().max_number_of_requests_per_session(), 7);
            assert_eq!(session.advanced.events.before_store.snapshot().len(), 1);
        }
        assert_eq!(created.load(Ordering::SeqCst), 1);
        assert_eq!(disposed.load(Ordering::SeqCst), 1);
        on_created.unregister();
        drop(store.open_session().expect("session"));
        assert_eq!(created.load(Ordering::SeqCst), 1);
        assert_eq!(disposed.load(Ordering::SeqCst), 2);
    }

    /// Ports of the client-side cases of the Node.js client's
    /// test/Documents/Session/OptimisticConcurrencyModeTest.ts and the `prepareForSaveChanges`
    /// cases of test/Ported/Issues/RavenDB_25154.ts (MIT); the cases that need a server are in
    /// tests/session/optimistic_concurrency_mode.rs.
    mod optimistic_concurrency_mode {
        use super::*;
        use crate::documents::commands::batches::CommandType;
        use crate::documents::conventions::DocumentConventions;
        use crate::documents::session::OptimisticConcurrencyMode::{
            self, None, Writes, WritesAndReads,
        };
        use serde_json::json;

        fn open(mode: Option<OptimisticConcurrencyMode>) -> (DocumentStore, DocumentSession) {
            let store = offline_store();
            let mut options = SessionOptions::new();
            options.optimistic_concurrency_mode = mode;
            let session = store.open_session_with(options).expect("session");
            (store, session)
        }

        #[allow(deprecated)]
        fn use_optimistic_concurrency(session: &mut DocumentSession) -> bool {
            session.advanced().use_optimistic_concurrency()
        }

        #[allow(deprecated)]
        fn set_use_optimistic_concurrency(
            session: &mut DocumentSession,
            value: bool,
        ) -> Result<()> {
            session.advanced().set_use_optimistic_concurrency(value)
        }

        #[test]
        fn the_mode_setter_updates_the_deprecated_flag() {
            // modeSetter_updatesUseOptimisticConcurrencyField_whenCalledAfterSessionOptions
            let (_store, mut session) = open(Some(WritesAndReads));
            session
                .advanced()
                .set_optimistic_concurrency_mode(None)
                .expect("mode");
            assert!(!use_optimistic_concurrency(&mut session));
            assert_eq!(session.advanced().optimistic_concurrency_mode(), None);

            // modeSetter_updatesUseOptimisticConcurrencyField
            let (_store, mut session) = open(Option::None);
            assert!(!use_optimistic_concurrency(&mut session));
            session
                .advanced()
                .set_optimistic_concurrency_mode(WritesAndReads)
                .expect("mode");
            assert_eq!(
                session.advanced().optimistic_concurrency_mode(),
                WritesAndReads
            );
            assert!(use_optimistic_concurrency(&mut session));
            session
                .advanced()
                .set_optimistic_concurrency_mode(None)
                .expect("mode");
            assert!(!use_optimistic_concurrency(&mut session));
        }

        #[test]
        fn the_deprecated_flag_maps_to_writes_or_none() {
            // useOptimisticConcurrency_mapsCorrectly
            let (_store, mut session) = open(Option::None);
            assert_eq!(session.advanced().optimistic_concurrency_mode(), None);
            set_use_optimistic_concurrency(&mut session, true).expect("flag");
            assert_eq!(session.advanced().optimistic_concurrency_mode(), Writes);
            set_use_optimistic_concurrency(&mut session, false).expect("flag");
            assert_eq!(session.advanced().optimistic_concurrency_mode(), None);
        }

        #[test]
        fn sessions_take_the_mode_from_their_options_or_the_conventions() {
            // canConfigureOptimisticConcurrencyModeForSessions
            for mode in [WritesAndReads, Writes, None] {
                let (_store, mut session) = open(Some(mode));
                assert_eq!(session.advanced().optimistic_concurrency_mode(), mode);
            }

            let conventions = DocumentConventions::builder()
                .optimistic_concurrency_mode(WritesAndReads)
                .build()
                .expect("conventions");
            let store = DocumentStore::builder()
                .urls(["http://127.0.0.1:1"])
                .database("db")
                .conventions(conventions)
                .initialize()
                .expect("store");
            let mut session = store.open_session().expect("session");
            assert_eq!(
                session.advanced().optimistic_concurrency_mode(),
                WritesAndReads
            );
            let mut session = store
                .open_session_with(SessionOptions::new().optimistic_concurrency_mode(None))
                .expect("session");
            assert_eq!(session.advanced().optimistic_concurrency_mode(), None);

            // noTracking_withOptimisticConcurrencyMode_{mode}_fromConventions_shouldThrow
            let error = store
                .open_session_with(SessionOptions::new().no_tracking(true))
                .expect_err("no tracking");
            assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
            assert_eq!(
                error.to_string(),
                "optimistic_concurrency_mode cannot be set to WritesAndReads when no_tracking is true."
            );

            // The checks of the options themselves (SessionOptions::validate has the cases).
            let error = offline_store()
                .open_session_with(
                    SessionOptions::new()
                        .transaction_mode(TransactionMode::ClusterWide)
                        .optimistic_concurrency_mode(Writes),
                )
                .expect_err("cluster wide");
            assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
        }

        #[test]
        fn the_mode_and_the_deprecated_flag_exclude_each_other() {
            // useOptimisticConcurrency_afterSessionOptionsOptimisticConcurrencyMode_shouldThrow
            let (_store, mut session) = open(Some(WritesAndReads));
            let error = set_use_optimistic_concurrency(&mut session, true).expect_err("set");
            assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
            assert!(
                error
                    .to_string()
                    .starts_with("use_optimistic_concurrency cannot be set")
            );

            // useOptimisticConcurrency_afterOptimisticConcurrencyMode_shouldThrow
            let (_store, mut session) = open(Option::None);
            session
                .advanced()
                .set_optimistic_concurrency_mode(Writes)
                .expect("mode");
            assert!(set_use_optimistic_concurrency(&mut session, true).is_err());

            // optimisticConcurrencyMode_afterUseOptimisticConcurrency_shouldThrow
            let (_store, mut session) = open(Option::None);
            set_use_optimistic_concurrency(&mut session, true).expect("flag");
            let error = session
                .advanced()
                .set_optimistic_concurrency_mode(WritesAndReads)
                .expect_err("mode");
            assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");
            assert!(
                error
                    .to_string()
                    .starts_with("optimistic_concurrency_mode cannot be set")
            );
            assert_eq!(session.advanced().optimistic_concurrency_mode(), Writes);
        }

        #[test]
        fn registering_needs_an_id() {
            // registerForConcurrencyCheck withEmptyId_shouldThrow
            let (_store, mut session) = open(Option::None);
            let error = session
                .advanced()
                .register_for_concurrency_check("", Some("cv"))
                .expect_err("empty id");
            assert!(matches!(error, Error::InvalidArgument { .. }), "{error}");
        }

        fn loaded(id: &str, change_vector: &str) -> serde_json::Value {
            json!({ "Name": id, "@metadata": { "@id": id, "@change-vector": change_vector,
                    "@collection": "Items" } })
        }

        /// The JSON of the batch's tracked-changes command, which goes first.
        fn track_command(
            data: &crate::documents::session::in_memory_document_session_operations::SaveChangesData,
        ) -> Option<String> {
            let command = data.session_commands.first()?;
            (command.command_type() == CommandType::BatchTrackChanges).then(|| {
                command
                    .to_json(&DocumentConventions::default())
                    .expect("json")
                    .get()
                    .to_owned()
            })
        }

        // RavenDB_25154 writesAndReads_ModifiedEntityShouldBeExcludedFromBatchTrackChangesCommand.
        #[test]
        fn writes_and_reads_checks_what_was_read_but_not_written() {
            let (_store, mut session) = open(Some(WritesAndReads));
            let advanced = session.advanced();
            advanced
                .track_entity::<Item>(loaded("employees/1-A", "A:1-x"), false)
                .expect("tracked");
            let egor = advanced
                .track_entity::<Item>(loaded("employees/2-A", "A:2-x"), false)
                .expect("tracked");
            advanced
                .track_entity::<Item>(loaded("employees/3-A", "A:3-x"), false)
                .expect("tracked");
            egor.modify(|e| e.name = "Egor Modified".into());

            let data = advanced.prepare_for_save_changes().expect("prepared");
            assert_eq!(
                track_command(&data).as_deref(),
                Some(
                    r#"{"Type":"BatchTrackChanges","TrackedEntities":{"employees/1-A":"A:1-x","employees/3-A":"A:3-x"}}"#
                )
            );
            let puts: Vec<_> = data.session_commands[1..]
                .iter()
                .map(|c| (c.command_type(), c.id().map(str::to_owned)))
                .collect();
            assert_eq!(puts, [(CommandType::Put, Some("employees/2-A".to_owned()))]);
            assert_eq!(data.slots.len(), data.session_commands.len());
        }

        // RavenDB_25154 writesAndReads_DeferredDeleteById_IsStillCheckedByBatchTrackChangesCommand,
        // plus the other reads tracked: includes, missing documents and new documents.
        #[test]
        fn writes_and_reads_checks_deferred_deletes_includes_and_missing_ids() {
            let (_store, mut session) = open(Some(WritesAndReads));
            let advanced = session.advanced();
            advanced
                .track_entity::<Item>(loaded("employees/1-A", "A:1-x"), false)
                .expect("tracked");
            advanced
                .track_entity::<Item>(loaded("employees/2-A", "A:2-x"), false)
                .expect("tracked");
            let includes = json!({ "addresses/1": loaded("addresses/1", "A:5-x") });
            advanced.register_includes(includes.as_object().expect("object"));
            advanced.register_missing("employees/9-A");
            session.delete_by_id("employees/2-A").expect("deleted");

            let data = session
                .advanced()
                .prepare_for_save_changes()
                .expect("prepared");
            assert_eq!(
                track_command(&data).as_deref(),
                Some(
                    r#"{"Type":"BatchTrackChanges","TrackedEntities":{"employees/1-A":"A:1-x","employees/2-A":"A:2-x","addresses/1":"A:5-x","employees/9-A":""}}"#
                )
            );
            assert_eq!(data.session_commands.len(), 1, "only the check");
            assert!(data.deferred_commands.iter().any(
                |c| c.command_type() == CommandType::Delete && c.id() == Some("employees/2-A")
            ));

            // A new document's put checks itself ("must not exist yet").
            let mut session = open(Some(WritesAndReads)).1;
            session
                .store_with_id(item("new"), "items/1")
                .expect("stored");
            let data = session
                .advanced()
                .prepare_for_save_changes()
                .expect("prepared");
            assert_eq!(
                track_command(&data).as_deref(),
                Some(r#"{"Type":"BatchTrackChanges","TrackedEntities":{}}"#)
            );
        }

        #[test]
        fn evicted_and_cleared_reads_are_not_checked_and_writes_only_tracks_nothing() {
            let (_store, mut session) = open(Some(WritesAndReads));
            let jerry = session
                .advanced()
                .track_entity::<Item>(loaded("employees/1-A", "A:1-x"), false)
                .expect("tracked");
            session.advanced().evict(&jerry);
            let data = session
                .advanced()
                .prepare_for_save_changes()
                .expect("prepared");
            assert!(data.session_commands.is_empty());

            session
                .advanced()
                .track_entity::<Item>(loaded("employees/1-A", "A:1-x"), false)
                .expect("tracked");
            session.advanced().clear();
            let data = session
                .advanced()
                .prepare_for_save_changes()
                .expect("prepared");
            assert!(data.session_commands.is_empty());

            // Writes (and None) check only what they write; registrations count in every mode.
            for mode in [Writes, None] {
                let (_store, mut session) = open(Some(mode));
                session
                    .advanced()
                    .track_entity::<Item>(loaded("employees/1-A", "A:1-x"), false)
                    .expect("tracked");
                session.advanced().register_missing("employees/9-A");
                let data = session
                    .advanced()
                    .prepare_for_save_changes()
                    .expect("prepared");
                assert!(data.session_commands.is_empty(), "{mode}");

                session
                    .advanced()
                    .register_for_concurrency_check("employees/1-A", Some("A:1-x"))
                    .expect("registered");
                let data = session
                    .advanced()
                    .prepare_for_save_changes()
                    .expect("prepared");
                assert_eq!(
                    track_command(&data).as_deref(),
                    Some(
                        r#"{"Type":"BatchTrackChanges","TrackedEntities":{"employees/1-A":"A:1-x"}}"#
                    )
                );
            }
        }

        #[tokio::test]
        async fn registrations_need_tracking() {
            // registerForConcurrencyCheck isNotSupportedInANoTrackingSession
            let store = offline_store();
            let mut session = store
                .open_session_with(SessionOptions::new().no_tracking(true))
                .expect("session");
            session
                .advanced()
                .register_for_concurrency_check("docs/watched", Some("A:1-aaaaaaaaaaaaaaaaaaaaaa"))
                .expect("registered");
            let error = session.save_changes().await.expect_err("no tracking");
            assert!(matches!(error, Error::InvalidOperation { .. }), "{error}");

            // disabledOnly_sendsNoRequest
            let mut session = store.open_session().expect("session");
            let advanced = session.advanced();
            advanced
                .register_for_concurrency_check("docs/watched", Some("A:1-aaaaaaaaaaaaaaaaaaaaaa"))
                .expect("registered");
            advanced
                .register_for_concurrency_check("docs/watched", Option::None)
                .expect("registered");
            session.save_changes().await.expect("nothing to send");
            assert_eq!(session.advanced().number_of_requests(), 0);
        }
    }
}
