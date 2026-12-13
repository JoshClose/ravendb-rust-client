//! Port of the session parts of `Raven.Client/Documents/Session/Events.cs`: the event
//! arguments of `OnBeforeStore`, `OnAfterSaveChanges`, `OnBeforeDelete`, `OnBeforeQuery`,
//! `OnBeforeConversionToDocument`, `OnAfterConversionToDocument`,
//! `OnBeforeConversionToEntity`, `OnAfterConversionToEntity`, `OnSessionCreated` and
//! `OnSessionDisposing`.
//!
//! C# events become closures (ADR-0001, porting guide). Closures registered on the
//! [`DocumentStore`](crate::DocumentStore) are copied into every session opened afterwards,
//! as C#'s `RegisterEvents` does; closures registered on a session apply to it alone. Each
//! registration returns an [`EventRegistration`] that removes the closure again.
//!
//! The entity closures get the entity and its metadata, not the session: they run while the
//! session is busy (in `save_changes`, during a load), so they can't call it. Rust has no
//! `object`, so the entity is offered typed: `event.entity::<User>()` is `None` for other
//! types. [`BeforeQueryEvent`] does offer the session, read-only: the query that raises it
//! holds the session and lends it out.

use super::document_query_customization::DocumentQueryCustomization;
use super::{AdvancedSessionOperations, DocumentSession};
use crate::documents::conventions::EntityType;
use crate::documents::events::EventRegistration;
use serde_json::{Map, Value};
use std::any::Any;
use std::fmt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, PoisonError, RwLock, Weak};

/// Port of `BeforeStoreEventArgs`: an entity is about to be written by `save_changes`.
///
/// The handler may change the entity ([`entity_mut`](Self::entity_mut)) and its metadata
/// ([`metadata_mut`](Self::metadata_mut)); the session serializes it again afterwards.
pub struct BeforeStoreEvent<'a> {
    document_id: &'a str,
    entity: &'a mut (dyn Any + Send + Sync),
    entity_type: EntityType,
    metadata: &'a mut Map<String, Value>,
    metadata_accessed: bool,
}

impl<'a> BeforeStoreEvent<'a> {
    pub(crate) fn new(
        document_id: &'a str,
        entity: &'a mut (dyn Any + Send + Sync),
        entity_type: EntityType,
        metadata: &'a mut Map<String, Value>,
    ) -> Self {
        Self {
            document_id,
            entity,
            entity_type,
            metadata,
            metadata_accessed: false,
        }
    }

    /// Port of `DocumentId` (empty or a prefix such as `users/` for server-generated ids).
    pub fn document_id(&self) -> &str {
        self.document_id
    }

    /// The entity's type.
    pub fn entity_type(&self) -> EntityType {
        self.entity_type
    }

    /// Port of `Entity`: the entity, if it is a `T`.
    pub fn entity<T: Any>(&self) -> Option<&T> {
        self.entity.downcast_ref()
    }

    /// The entity, mutably, if it is a `T`.
    pub fn entity_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.entity.downcast_mut()
    }

    /// The document's metadata.
    pub fn metadata(&self) -> &Map<String, Value> {
        self.metadata
    }

    /// Port of `DocumentMetadata`: the metadata, for changes that are saved with the
    /// document.
    pub fn metadata_mut(&mut self) -> &mut Map<String, Value> {
        self.metadata_accessed = true;
        self.metadata
    }

    pub(crate) fn metadata_accessed(&self) -> bool {
        self.metadata_accessed
    }
}

impl fmt::Debug for BeforeStoreEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BeforeStoreEvent")
            .field("document_id", &self.document_id)
            .field("entity_type", &self.entity_type)
            .finish_non_exhaustive()
    }
}

/// Port of `AfterSaveChangesEventArgs`: a document was written by `save_changes` (or patched
/// by a deferred patch).
pub struct AfterSaveChangesEvent<'a> {
    pub(crate) document_id: &'a str,
    pub(crate) entity: Option<&'a (dyn Any + Send + Sync)>,
    pub(crate) metadata: &'a Map<String, Value>,
}

impl AfterSaveChangesEvent<'_> {
    /// Port of `DocumentId`: the document's id, as the server assigned it.
    pub fn document_id(&self) -> &str {
        self.document_id
    }

    /// Port of `Entity`: the entity, if it is a `T` (and not borrowed by a guard).
    pub fn entity<T: Any>(&self) -> Option<&T> {
        self.entity.and_then(|entity| entity.downcast_ref())
    }

    /// Port of `DocumentMetadata`: the metadata after the save.
    pub fn metadata(&self) -> &Map<String, Value> {
        self.metadata
    }
}

impl fmt::Debug for AfterSaveChangesEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AfterSaveChangesEvent")
            .field("document_id", &self.document_id)
            .finish_non_exhaustive()
    }
}

/// Port of `BeforeDeleteEventArgs`: `save_changes` is about to delete a document.
pub struct BeforeDeleteEvent<'a> {
    pub(crate) document_id: &'a str,
    pub(crate) entity: Option<&'a (dyn Any + Send + Sync)>,
    pub(crate) metadata: Option<&'a Map<String, Value>>,
}

impl BeforeDeleteEvent<'_> {
    /// Port of `DocumentId`.
    pub fn document_id(&self) -> &str {
        self.document_id
    }

    /// Port of `Entity`: the entity, if it is a `T`. `None` for documents deleted by id that
    /// the session didn't track.
    pub fn entity<T: Any>(&self) -> Option<&T> {
        self.entity.and_then(|entity| entity.downcast_ref())
    }

    /// Port of `DocumentMetadata`, for tracked documents.
    pub fn metadata(&self) -> Option<&Map<String, Value>> {
        self.metadata
    }
}

impl fmt::Debug for BeforeDeleteEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BeforeDeleteEvent")
            .field("document_id", &self.document_id)
            .finish_non_exhaustive()
    }
}

/// Port of `BeforeQueryEventArgs`: the session is about to run a query.
///
/// The handler may change the query through
/// [`query_customization`](Self::query_customization) (wait for non-stale results, skip the
/// cache, skip tracking, change the [`IndexQuery`](crate::documents::queries::IndexQuery)
/// in a `before_query_executed` callback, …); the query is built and sent afterwards.
///
/// ```no_run
/// # fn demo(store: ravendb_client::DocumentStore) {
/// store.on_before_query(|event| {
///     event.query_customization().no_caching();
/// });
/// # }
/// ```
///
/// The event is raised where C# raises it (`InitializeQueryOperation`): once for each
/// document query and raw query that is run (`.await`, `first`, `single`, `any`, `count`,
/// …), queued lazily (`lazily`, `count_lazily`) or streamed (`stream`). As in C#,
/// `stream_into`, aggregation (facet) queries, suggestion queries and
/// [`index_query`](super::DocumentQuery::index_query) don't raise it.
///
/// A query streamed as an [`IndexQuery`](crate::documents::queries::IndexQuery)
/// ([`stream_query`](AdvancedSessionOperations::stream_query),
/// [`stream_raw_query`](AdvancedSessionOperations::stream_raw_query)) raises it too. It has
/// no query builder, so the handlers customize a raw query with the same RQL, and what
/// they change is applied to the `IndexQuery` that is sent.
///
/// A lazy query can't run `after_query_executed` callbacks (see
/// [`lazily`](super::DocumentQuery::lazily)), whether the query or a handler of this event
/// added them: it fails with [`Error::InvalidOperation`](crate::Error::InvalidOperation).
pub struct BeforeQueryEvent<'q, 's> {
    query_customization: DocumentQueryCustomization<'q, 's>,
}

impl<'q, 's> BeforeQueryEvent<'q, 's> {
    pub(crate) fn new(query_customization: DocumentQueryCustomization<'q, 's>) -> Self {
        Self {
            query_customization,
        }
    }

    /// Port of `Session`: the session that runs the query, read-only (the query holds it).
    pub fn session(&self) -> &AdvancedSessionOperations {
        self.query_customization.session()
    }

    /// Port of `QueryCustomization`: the settings of the query about to run.
    pub fn query_customization(&mut self) -> &mut DocumentQueryCustomization<'q, 's> {
        &mut self.query_customization
    }
}

impl fmt::Debug for BeforeQueryEvent<'_, '_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BeforeQueryEvent")
            .field("query_customization", &self.query_customization)
            .finish_non_exhaustive()
    }
}

/// Port of `BeforeConversionToDocumentEventArgs`: an entity is about to be serialized.
///
/// Unlike C#, the handler sees the entity read-only: the session also serializes entities to
/// answer `has_changes` and `what_changed`, which don't change them. Change entities in
/// [`on_before_store`](crate::DocumentStore::on_before_store), or change the JSON in
/// [`on_after_conversion_to_document`](crate::DocumentStore::on_after_conversion_to_document).
pub struct BeforeConversionToDocumentEvent<'a> {
    pub(crate) id: &'a str,
    pub(crate) entity: &'a (dyn Any + Send + Sync),
}

impl BeforeConversionToDocumentEvent<'_> {
    /// Port of `Id`.
    pub fn id(&self) -> &str {
        self.id
    }

    /// Port of `Entity`: the entity, if it is a `T`.
    pub fn entity<T: Any>(&self) -> Option<&T> {
        self.entity.downcast_ref()
    }
}

impl fmt::Debug for BeforeConversionToDocumentEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BeforeConversionToDocumentEvent")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Port of `AfterConversionToDocumentEventArgs`: an entity was serialized; the handler may
/// change the JSON.
pub struct AfterConversionToDocumentEvent<'a> {
    pub(crate) id: &'a str,
    pub(crate) entity: Option<&'a (dyn Any + Send + Sync)>,
    pub(crate) document: &'a mut Value,
}

impl AfterConversionToDocumentEvent<'_> {
    /// Port of `Id`.
    pub fn id(&self) -> &str {
        self.id
    }

    /// Port of `Entity`: the entity, if it is a `T`.
    pub fn entity<T: Any>(&self) -> Option<&T> {
        self.entity.and_then(|entity| entity.downcast_ref())
    }

    /// Port of `Document`: the serialized document, with its `@metadata`.
    pub fn document(&self) -> &Value {
        self.document
    }

    /// The serialized document, to change what is compared and stored.
    pub fn document_mut(&mut self) -> &mut Value {
        self.document
    }
}

impl fmt::Debug for AfterConversionToDocumentEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AfterConversionToDocumentEvent")
            .field("id", &self.id)
            .field("document", &self.document)
            .finish_non_exhaustive()
    }
}

/// Port of `BeforeConversionToEntityEventArgs`: a document from the server is about to be
/// deserialized; the handler may change the JSON first.
pub struct BeforeConversionToEntityEvent<'a> {
    pub(crate) id: &'a str,
    pub(crate) entity_type: EntityType,
    pub(crate) document: &'a mut Value,
}

impl BeforeConversionToEntityEvent<'_> {
    /// Port of `Id`.
    pub fn id(&self) -> &str {
        self.id
    }

    /// Port of `Type`: the type the document is loaded as.
    pub fn entity_type(&self) -> EntityType {
        self.entity_type
    }

    /// Port of `Document`.
    pub fn document(&self) -> &Value {
        self.document
    }

    /// The document, to change what is deserialized.
    pub fn document_mut(&mut self) -> &mut Value {
        self.document
    }
}

impl fmt::Debug for BeforeConversionToEntityEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("BeforeConversionToEntityEvent")
            .field("id", &self.id)
            .field("document", &self.document)
            .finish_non_exhaustive()
    }
}

/// Port of `AfterConversionToEntityEventArgs`: a document was deserialized; the handler may
/// change the entity.
pub struct AfterConversionToEntityEvent<'a> {
    pub(crate) id: &'a str,
    pub(crate) document: &'a Value,
    pub(crate) entity: &'a mut (dyn Any + Send + Sync),
}

impl AfterConversionToEntityEvent<'_> {
    /// Port of `Id`.
    pub fn id(&self) -> &str {
        self.id
    }

    /// Port of `Document`.
    pub fn document(&self) -> &Value {
        self.document
    }

    /// Port of `Entity`: the entity, if it is a `T`.
    pub fn entity<T: Any>(&self) -> Option<&T> {
        self.entity.downcast_ref()
    }

    /// The entity, mutably, if it is a `T`.
    pub fn entity_mut<T: Any>(&mut self) -> Option<&mut T> {
        self.entity.downcast_mut()
    }
}

impl fmt::Debug for AfterConversionToEntityEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("AfterConversionToEntityEvent")
            .field("id", &self.id)
            .finish_non_exhaustive()
    }
}

/// Port of `SessionCreatedEventArgs`: a session was opened. The handler may register session
/// events or change session settings.
pub struct SessionCreatedEvent<'a> {
    pub(crate) session: &'a mut DocumentSession,
}

impl SessionCreatedEvent<'_> {
    /// Port of `Session`.
    pub fn session(&mut self) -> &mut DocumentSession {
        self.session
    }
}

impl fmt::Debug for SessionCreatedEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionCreatedEvent")
            .finish_non_exhaustive()
    }
}

/// Port of `SessionDisposingEventArgs`: a session is being dropped.
pub struct SessionDisposingEvent<'a> {
    pub(crate) session: &'a DocumentSession,
}

impl SessionDisposingEvent<'_> {
    /// Port of `Session`.
    pub fn session(&self) -> &DocumentSession {
        self.session
    }
}

impl fmt::Debug for SessionDisposingEvent<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionDisposingEvent")
            .finish_non_exhaustive()
    }
}

pub(crate) type BeforeStoreHandler = dyn Fn(&mut BeforeStoreEvent<'_>) + Send + Sync;
pub(crate) type AfterSaveChangesHandler = dyn Fn(&AfterSaveChangesEvent<'_>) + Send + Sync;
pub(crate) type BeforeDeleteHandler = dyn Fn(&BeforeDeleteEvent<'_>) + Send + Sync;
pub(crate) type BeforeQueryHandler = dyn Fn(&mut BeforeQueryEvent<'_, '_>) + Send + Sync;
pub(crate) type BeforeConversionToDocumentHandler =
    dyn Fn(&BeforeConversionToDocumentEvent<'_>) + Send + Sync;
pub(crate) type AfterConversionToDocumentHandler =
    dyn Fn(&mut AfterConversionToDocumentEvent<'_>) + Send + Sync;
pub(crate) type BeforeConversionToEntityHandler =
    dyn Fn(&mut BeforeConversionToEntityEvent<'_>) + Send + Sync;
pub(crate) type AfterConversionToEntityHandler =
    dyn Fn(&mut AfterConversionToEntityEvent<'_>) + Send + Sync;
pub(crate) type SessionCreatedHandler = dyn Fn(&mut SessionCreatedEvent<'_>) + Send + Sync;
pub(crate) type SessionDisposingHandler = dyn Fn(&SessionDisposingEvent<'_>) + Send + Sync;

type Entries<F> = RwLock<Vec<(u64, Arc<F>)>>;

/// The closures registered for one event.
pub(crate) struct Handlers<F: ?Sized> {
    entries: Arc<Entries<F>>,
    next_id: Arc<AtomicU64>,
}

impl<F: ?Sized> Default for Handlers<F> {
    fn default() -> Self {
        Self {
            entries: Arc::new(RwLock::new(Vec::new())),
            next_id: Arc::new(AtomicU64::new(1)),
        }
    }
}

impl<F: ?Sized> fmt::Debug for Handlers<F> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Handlers")
            .field("count", &self.read().len())
            .finish()
    }
}

impl<F: ?Sized + Send + Sync + 'static> Handlers<F> {
    /// Registers a closure (C#'s `+=`).
    pub(crate) fn add(&self, handler: Arc<F>) -> EventRegistration {
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        self.entries
            .write()
            .unwrap_or_else(PoisonError::into_inner)
            .push((id, handler));
        let entries: Weak<Entries<F>> = Arc::downgrade(&self.entries);
        EventRegistration::new(move || {
            if let Some(entries) = entries.upgrade() {
                entries
                    .write()
                    .unwrap_or_else(PoisonError::into_inner)
                    .retain(|(other, _)| *other != id);
            }
        })
    }

    /// The registered closures, copied so none runs while the list is locked.
    pub(crate) fn snapshot(&self) -> Vec<Arc<F>> {
        self.read().iter().map(|(_, h)| Arc::clone(h)).collect()
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.read().is_empty()
    }

    /// A new, independent list starting with this one's closures (C#'s `RegisterEvents`
    /// copies the store's handlers into the session).
    fn copy(&self) -> Self {
        let copy = Self::default();
        {
            let mut entries = copy.entries.write().unwrap_or_else(PoisonError::into_inner);
            for (id, handler) in self.read().iter() {
                entries.push((*id, Arc::clone(handler)));
            }
        }
        copy.next_id
            .store(self.next_id.load(Ordering::Relaxed), Ordering::Relaxed);
        copy
    }
}

impl<F: ?Sized> Handlers<F> {
    fn read(&self) -> std::sync::RwLockReadGuard<'_, Vec<(u64, Arc<F>)>> {
        self.entries.read().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The session events of a store or a session.
#[derive(Debug, Default)]
pub(crate) struct SessionEvents {
    pub(crate) before_store: Handlers<BeforeStoreHandler>,
    pub(crate) after_save_changes: Handlers<AfterSaveChangesHandler>,
    pub(crate) before_delete: Handlers<BeforeDeleteHandler>,
    pub(crate) before_query: Handlers<BeforeQueryHandler>,
    pub(crate) before_conversion_to_document: Handlers<BeforeConversionToDocumentHandler>,
    pub(crate) after_conversion_to_document: Handlers<AfterConversionToDocumentHandler>,
    pub(crate) before_conversion_to_entity: Handlers<BeforeConversionToEntityHandler>,
    pub(crate) after_conversion_to_entity: Handlers<AfterConversionToEntityHandler>,
    pub(crate) session_disposing: Handlers<SessionDisposingHandler>,
}

impl SessionEvents {
    /// The events of a new session: copies of the store's (C#'s `RegisterEvents`).
    pub(crate) fn copy(&self) -> Self {
        Self {
            before_store: self.before_store.copy(),
            after_save_changes: self.after_save_changes.copy(),
            before_delete: self.before_delete.copy(),
            before_query: self.before_query.copy(),
            before_conversion_to_document: self.before_conversion_to_document.copy(),
            after_conversion_to_document: self.after_conversion_to_document.copy(),
            before_conversion_to_entity: self.before_conversion_to_entity.copy(),
            after_conversion_to_entity: self.after_conversion_to_entity.copy(),
            session_disposing: self.session_disposing.copy(),
        }
    }

    pub(crate) fn invoke_before_delete(&self, event: &BeforeDeleteEvent<'_>) {
        for handler in self.before_delete.snapshot() {
            handler(event);
        }
    }
}

/// The session events registered on a store: the ones copied into each new session, and
/// `session_created`, which runs before a session exists.
#[derive(Debug, Default)]
pub(crate) struct StoreSessionEvents {
    pub(crate) session: SessionEvents,
    pub(crate) session_created: Handlers<SessionCreatedHandler>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[test]
    fn copies_are_independent() {
        let store = SessionEvents::default();
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let registration = store.after_save_changes.add(Arc::new(move |_| {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        let session = store.copy();
        let _later = store.after_save_changes.add(Arc::new(|_| {}));
        assert_eq!(session.after_save_changes.snapshot().len(), 1);
        let metadata = Map::new();
        for handler in session.after_save_changes.snapshot() {
            handler(&AfterSaveChangesEvent {
                document_id: "a",
                entity: None,
                metadata: &metadata,
            });
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        registration.unregister();
        assert_eq!(store.after_save_changes.snapshot().len(), 1);
        assert_eq!(session.after_save_changes.snapshot().len(), 1);
        assert!(session.before_store.is_empty());
        assert!(format!("{:?}", session.before_delete).contains("count"));
    }

    #[test]
    fn events_offer_the_entity_typed() {
        let mut entity: u32 = 1;
        let mut metadata = Map::new();
        let mut event =
            BeforeStoreEvent::new("a/1", &mut entity, EntityType::of::<u32>(), &mut metadata);
        assert_eq!(event.entity::<u32>(), Some(&1));
        assert_eq!(event.entity::<i64>(), None);
        *event.entity_mut::<u32>().expect("u32") = 2;
        assert!(!event.metadata_accessed());
        event.metadata_mut().insert("k".into(), Value::Bool(true));
        assert!(event.metadata_accessed());
        assert_eq!(event.document_id(), "a/1");
        assert!(event.entity_type().is::<u32>());
        assert!(event.metadata().contains_key("k"));
        assert!(format!("{event:?}").contains("a/1"));
        assert_eq!(entity, 2);
    }
}
