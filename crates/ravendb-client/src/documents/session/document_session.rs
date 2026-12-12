//! Port of `Raven.Client/Documents/Session/AsyncDocumentSession.cs` (and its sync twin
//! `DocumentSession.cs`): the session's public API, and `DocumentStore.OpenAsyncSession`.

use super::doc::Doc;
use super::document::Document;
use super::document_info::ConcurrencyCheckMode;
use super::events::{
    AfterConversionToDocumentEvent, AfterConversionToEntityEvent, AfterSaveChangesEvent,
    BeforeConversionToDocumentEvent, BeforeConversionToEntityEvent, BeforeDeleteEvent,
    BeforeStoreEvent, SessionCreatedEvent, SessionDisposingEvent,
};
use super::loaders::{LoadBuilder, LoadManyBuilder, MultiLoaderWithInclude};
use super::operations::batch_operation::BatchOperation;
use super::{AdvancedSessionOperations, SessionInfo, SessionOptions, ShardedBatchBehavior};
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
        let handlers = self
            .advanced
            .store
            .session_events()
            .session_disposing
            .snapshot();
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
        let session_info = SessionInfo::for_session(
            &conventions,
            &database,
            options.no_caching,
            self.last_transaction_index(&database),
        );
        let sharded_behavior = options.sharded_batch_behavior.unwrap_or_default();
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
                disable_atomic_document_writes_in_cluster_wide_transaction: options
                    .disable_atomic_document_writes_in_cluster_wide_transaction,
                use_optimistic_concurrency: conventions.use_optimistic_concurrency(),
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

    /// Port of `OnSessionDisposing`: runs when a session of this store is dropped.
    pub fn on_session_disposing(
        &self,
        handler: impl Fn(&SessionDisposingEvent<'_>) + Send + Sync + 'static,
    ) -> EventRegistration {
        self.session_events()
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
}
