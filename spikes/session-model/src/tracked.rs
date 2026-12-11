//! Design (a): tracked handles.
//!
//! `load::<T>` returns `Doc<T>`, a cheap, cloneable, `Send + Sync` handle to an entity owned by
//! the session's identity map (`Arc<Cell<T>>`, the cell holding an `RwLock<T>`). Loading the
//! same id twice returns the same handle. Mutation goes through `modify(|t| ..)` or a `write()`
//! guard. `save_changes` serializes tracked entities, diffs them against the JSON snapshots and
//! sends one batch.
//!
//! The identity map is type-erased: entries hold `Arc<dyn Tracked>` and `load::<T>` downcasts
//! (via trait upcasting to `Arc<dyn Any + Send + Sync>`, stable since Rust 1.86).
//!
//! Lock rules:
//! - user code takes guards through `read`/`write`/`modify`; these block, like any `RwLock`;
//! - the session only ever `try_`-locks an entity, so a guard the user still holds turns into
//!   `Error::EntityLocked` instead of a deadlock;
//! - no guard is held across an `.await`: the session's async methods do all their entity work
//!   in synchronous sections before and after the request. `DocRef`/`DocMut` are the std guard
//!   types, so clippy's `await_holding_lock` catches them (denied here, warn by default for
//!   users), and they are `!Send`, so holding one across an `.await` in a spawned task doesn't
//!   compile.

use std::any::{Any, type_name};
use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};

use serde_json::{Map, Value};

use crate::common::{
    BeforeStoreEvent, BeforeStoreHandler, ChangeType, ConcurrencyCheckMode, Document,
    DocumentsChanges, Error, Metadata, Missing, SessionOptions, Store, deserialize_entity,
    entity_changed, id_and_change_vector, id_key, include_ids, is_server_generated, meta,
    metadata_of, missing_for, new_metadata, put_change_vector, serialize_body,
    update_metadata_from_result, with_metadata,
};
use crate::server::Command;

// ---------------------------------------------------------------------------------------------
// The handle
// ---------------------------------------------------------------------------------------------

struct Cell<T> {
    value: RwLock<T>,
    /// Set by `write`/`modify`; lets `save_changes` skip entities nobody borrowed mutably.
    dirty: AtomicBool,
    /// Kept for `Doc::id()`; the session's entry is authoritative.
    id: Mutex<Option<String>>,
}

/// A handle to a tracked entity. Clones share the same entity.
pub struct Doc<T> {
    cell: Arc<Cell<T>>,
}

impl<T> Clone for Doc<T> {
    fn clone(&self) -> Self {
        Doc {
            cell: Arc::clone(&self.cell),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Doc<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = self
            .cell
            .id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        match self.cell.value.try_read() {
            Ok(v) => f
                .debug_struct("Doc")
                .field("id", &id)
                .field("value", &*v)
                .finish(),
            Err(_) => f
                .debug_struct("Doc")
                .field("id", &id)
                .finish_non_exhaustive(),
        }
    }
}

/// Shared borrow of a `Doc<T>`. Don't hold it across `.await`.
///
/// An alias of the std guard on purpose: clippy's `await_holding_lock` (warn by default) only
/// recognizes std and parking_lot guard types, so a wrapper struct would escape it in user
/// code. tests/lint_proof.rs proves the lint fires.
pub type DocRef<'a, T> = RwLockReadGuard<'a, T>;

/// Exclusive borrow of a `Doc<T>`. Don't hold it across `.await`. See [`DocRef`].
pub type DocMut<'a, T> = RwLockWriteGuard<'a, T>;

impl<T: Document> Doc<T> {
    fn new(value: T, id: Option<String>) -> Self {
        Doc {
            cell: Arc::new(Cell {
                value: RwLock::new(value),
                dirty: AtomicBool::new(false),
                id: Mutex::new(id),
            }),
        }
    }

    /// The document id; `None` for a new document whose id the server will generate.
    pub fn id(&self) -> Option<String> {
        self.cell
            .id
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Borrows the entity. Blocks while a `write` guard exists on another thread; deadlocks if
    /// this thread holds one (the same id loaded twice is the same handle!).
    pub fn read(&self) -> DocRef<'_, T> {
        self.cell
            .value
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Borrows the entity mutably and marks it dirty.
    pub fn write(&self) -> DocMut<'_, T> {
        self.cell.dirty.store(true, Ordering::Release);
        self.cell
            .value
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Mutates the entity in a closure. The closure is synchronous, so the borrow can't span
    /// an `.await` by construction.
    pub fn modify<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.write())
    }

    /// Reads the entity in a closure.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.read())
    }

    /// A clone of the current value.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read().clone()
    }

    pub fn ptr_eq(&self, other: &Doc<T>) -> bool {
        Arc::ptr_eq(&self.cell, &other.cell)
    }

    /// The value, if this is the only handle (e.g. a no-tracking load).
    pub fn try_into_inner(self) -> Result<T, Doc<T>> {
        Arc::try_unwrap(self.cell)
            .map(|cell| {
                cell.value
                    .into_inner()
                    .unwrap_or_else(PoisonError::into_inner)
            })
            .map_err(|cell| Doc { cell })
    }

    fn key(&self) -> EntityKey {
        Arc::as_ptr(&self.cell).cast::<()>().addr()
    }
}

// ---------------------------------------------------------------------------------------------
// Type erasure: what the session needs from an entity without knowing T.
// ---------------------------------------------------------------------------------------------

trait Tracked: Any + Send + Sync {
    fn type_name(&self) -> &'static str;
    fn body(&self, id: &str, missing: Option<&Missing>) -> Result<Map<String, Value>, Error>;
    fn is_dirty(&self) -> bool;
    fn take_dirty(&self) -> bool;
    fn mark_dirty(&self);
    fn assign_id(&self, id: &str);
    fn before_store(
        &self,
        id: &str,
        metadata: &mut Metadata,
        handlers: &[BeforeStoreHandler],
    ) -> Result<(), Error>;
    fn replace(&self, id: &str, document: &Value) -> Result<(), Error>;
}

fn try_read<'a, T>(lock: &'a RwLock<T>, id: &str) -> Result<RwLockReadGuard<'a, T>, Error> {
    match lock.try_read() {
        Ok(g) => Ok(g),
        Err(TryLockError::Poisoned(p)) => Ok(p.into_inner()),
        Err(TryLockError::WouldBlock) => Err(Error::EntityLocked { id: id.to_owned() }),
    }
}

fn try_write<'a, T>(lock: &'a RwLock<T>, id: &str) -> Result<RwLockWriteGuard<'a, T>, Error> {
    match lock.try_write() {
        Ok(g) => Ok(g),
        Err(TryLockError::Poisoned(p)) => Ok(p.into_inner()),
        Err(TryLockError::WouldBlock) => Err(Error::EntityLocked { id: id.to_owned() }),
    }
}

impl<T: Document> Tracked for Cell<T> {
    fn type_name(&self) -> &'static str {
        type_name::<T>()
    }

    fn body(&self, id: &str, missing: Option<&Missing>) -> Result<Map<String, Value>, Error> {
        serialize_body(&*try_read(&self.value, id)?, missing)
    }

    fn is_dirty(&self) -> bool {
        self.dirty.load(Ordering::Acquire)
    }

    fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }

    fn mark_dirty(&self) {
        self.dirty.store(true, Ordering::Release);
    }

    fn assign_id(&self, id: &str) {
        *self.id.lock().unwrap_or_else(PoisonError::into_inner) = Some(id.to_owned());
        // Runs after the server accepted the batch, so it must not fail. A guard held across
        // save_changes (which clippy forbids) would make us skip the entity's id field.
        if let Ok(mut value) = try_write(&self.value, id) {
            value.set_id(id);
        }
    }

    fn before_store(
        &self,
        id: &str,
        metadata: &mut Metadata,
        handlers: &[BeforeStoreHandler],
    ) -> Result<(), Error> {
        let mut value = try_write(&self.value, id)?;
        for handler in handlers {
            handler(&mut BeforeStoreEvent::new(id, &mut *value, metadata));
        }
        Ok(())
    }

    fn replace(&self, id: &str, document: &Value) -> Result<(), Error> {
        let fresh: T = deserialize_entity(document, id)?;
        *try_write(&self.value, id)? = fresh;
        self.dirty.store(false, Ordering::Release);
        Ok(())
    }
}

// ---------------------------------------------------------------------------------------------
// The session
// ---------------------------------------------------------------------------------------------

/// `DocumentsByEntity` is keyed by reference in C#; here by the handle's allocation address,
/// which is stable and unique while the entry holds a clone of the `Arc`.
type EntityKey = usize;

/// `DocumentInfo`
struct Entry {
    id: String,
    change_vector: Option<String>,
    metadata: Metadata,
    metadata_touched: bool,
    /// The document as last read from or written to the server; `None` for a new document.
    snapshot: Option<Value>,
    missing: Option<Missing>,
    ignore_changes: bool,
    concurrency: ConcurrencyCheckMode,
    deleted: bool,
    seq: u64,
    entity: Arc<dyn Tracked>,
}

impl Entry {
    fn document(&self) -> Result<Value, Error> {
        Ok(with_metadata(
            self.entity.body(&self.id, self.missing.as_ref())?,
            &self.metadata,
        ))
    }

    /// Whether the entity may differ from the snapshot without serializing it.
    fn needs_diff(&self, options: &SessionOptions) -> bool {
        !options.dirty_tracking
            || self.snapshot.is_none()
            || self.metadata_touched
            || self.entity.is_dirty()
    }
}

enum Slot {
    Put(EntityKey),
    Delete(EntityKey),
    Deferred,
}

struct SavePlan {
    commands: Vec<Command>,
    slots: Vec<Slot>,
    /// Entities whose dirty flag was taken; restored if the batch fails.
    taken: Vec<EntityKey>,
    deferred_count: usize,
}

pub struct Session {
    store: Store,
    options: SessionOptions,
    entries: HashMap<EntityKey, Entry>,
    by_id: HashMap<String, EntityKey>,
    /// `IncludedDocumentsById`: raw JSON until someone loads it with a type.
    included: HashMap<String, Value>,
    known_missing: HashSet<String>,
    deferred: Vec<Command>,
    before_store: Vec<BeforeStoreHandler>,
    seq: u64,
}

impl Session {
    pub fn open(store: &Store) -> Self {
        Self::open_with(store, SessionOptions::default())
    }

    pub fn open_with(store: &Store, options: SessionOptions) -> Self {
        Session {
            store: store.clone(),
            options,
            entries: HashMap::new(),
            by_id: HashMap::new(),
            included: HashMap::new(),
            known_missing: HashSet::new(),
            deferred: Vec::new(),
            before_store: Vec::new(),
            seq: 0,
        }
    }

    /// `OnBeforeStore`
    pub fn on_before_store(
        &mut self,
        handler: impl Fn(&mut BeforeStoreEvent<'_>) + Send + Sync + 'static,
    ) {
        self.before_store.push(Arc::new(handler));
    }

    // --- loading ----------------------------------------------------------------------------

    pub async fn load<T: Document>(&mut self, id: &str) -> Result<Option<Doc<T>>, Error> {
        self.load_with_includes(id, &[]).await
    }

    pub async fn load_with_includes<T: Document>(
        &mut self,
        id: &str,
        includes: &[&str],
    ) -> Result<Option<Doc<T>>, Error> {
        let includes: Vec<String> = includes.iter().map(|s| (*s).to_owned()).collect();
        if !self.options.no_tracking
            && let Some(local) = self.local::<T>(id, &includes)?
        {
            return Ok(local);
        }
        let result = self.store.server().get(&[id.to_owned()], &includes).await;
        self.register_includes(result.includes);
        match result.results.into_iter().next().flatten() {
            Some(document) => self.track(document).map(Some),
            None => {
                self.register_missing(id);
                Ok(None)
            }
        }
    }

    /// `Some(..)` when the session can answer without the server (`CheckIfIdAlreadyIncluded`).
    fn local<T: Document>(
        &mut self,
        id: &str,
        includes: &[String],
    ) -> Result<Option<Option<Doc<T>>>, Error> {
        let key = id_key(id);
        if self.known_missing.contains(&key) {
            return Ok(Some(None));
        }
        let all_included = |session: &Self, document: Option<&Value>| {
            document.is_none_or(|d| {
                include_ids(d, includes)
                    .iter()
                    .all(|i| session.is_loaded(i))
            })
        };
        if let Some(&entity_key) = self.by_id.get(&key) {
            // Identity map hit: hand out the same handle; no deserialization, no clone.
            let snapshot = self.entries[&entity_key].snapshot.as_ref();
            if !all_included(self, snapshot) {
                return Ok(None);
            }
            return self.handle(entity_key).map(|d| Some(Some(d)));
        }
        if !all_included(self, self.included.get(&key)) {
            return Ok(None);
        }
        match self.included.remove(&key) {
            Some(document) => self.track(document).map(|d| Some(Some(d))),
            None => Ok(None),
        }
    }

    pub fn is_loaded(&self, id: &str) -> bool {
        let key = id_key(id);
        self.by_id.contains_key(&key)
            || self.included.contains_key(&key)
            || self.known_missing.contains(&key)
    }

    /// A port of `TrackEntity`: an already tracked entity wins over the server's copy
    /// ("we adhere to the current Unit of Work instance").
    fn track<T: Document>(&mut self, document: Value) -> Result<Doc<T>, Error> {
        let (id, change_vector) = id_and_change_vector(&document)?;
        if self.options.no_tracking {
            return Ok(Doc::new(deserialize_entity(&document, &id)?, Some(id)));
        }
        let key = id_key(&id);
        if let Some(&entity_key) = self.by_id.get(&key) {
            return self.handle(entity_key);
        }
        self.included.remove(&key);
        let entity: T = deserialize_entity(&document, &id)?;
        let missing = missing_for(&document, &entity, &self.options)?;
        let doc = Doc::new(entity, Some(id.clone()));
        self.seq += 1;
        self.entries.insert(
            doc.key(),
            Entry {
                id,
                change_vector,
                metadata: metadata_of(&document),
                metadata_touched: false,
                snapshot: Some(document),
                missing,
                ignore_changes: false,
                concurrency: ConcurrencyCheckMode::Auto,
                deleted: false,
                seq: self.seq,
                entity: doc.cell.clone(),
            },
        );
        self.by_id.insert(key, doc.key());
        Ok(doc)
    }

    fn handle<T: Document>(&self, entity_key: EntityKey) -> Result<Doc<T>, Error> {
        let entry = &self.entries[&entity_key];
        let any: Arc<dyn Any + Send + Sync> = entry.entity.clone();
        any.downcast::<Cell<T>>()
            .map(|cell| Doc { cell })
            .map_err(|_| Error::TypeMismatch {
                id: entry.id.clone(),
                expected: type_name::<T>(),
                actual: entry.entity.type_name(),
            })
    }

    fn register_includes(&mut self, includes: Map<String, Value>) {
        if self.options.no_tracking {
            return;
        }
        for (id, document) in includes {
            let key = id_key(&id);
            if document.is_null() {
                self.known_missing.insert(key);
            } else if !self.by_id.contains_key(&key) {
                self.included.insert(key, document);
            }
        }
    }

    fn register_missing(&mut self, id: &str) {
        if !self.options.no_tracking {
            self.known_missing.insert(id_key(id));
        }
    }

    /// A collection query; results merge into the identity map like loads do.
    pub async fn query<T: Document>(
        &mut self,
        filter: Option<(&str, Value)>,
    ) -> Result<Vec<Doc<T>>, Error> {
        let filter_ref = filter.as_ref().map(|(f, v)| (*f, v));
        let result = self
            .store
            .server()
            .query(T::COLLECTION, filter_ref, &[])
            .await;
        self.register_includes(result.includes);
        result.results.into_iter().map(|d| self.track(d)).collect()
    }

    // --- storing and deleting ---------------------------------------------------------------

    fn assert_tracking(&self) -> Result<(), Error> {
        if self.options.no_tracking {
            return Err(Error::InvalidOperation(
                "Cannot store entity. Entity tracking is disabled in this session.".into(),
            ));
        }
        Ok(())
    }

    /// Stores a new entity. Without an id on the entity, a HiLo id is generated (hence async).
    pub async fn store<T: Document>(&mut self, mut entity: T) -> Result<Doc<T>, Error> {
        self.assert_tracking()?;
        let (id, mode) = match entity.id() {
            Some(id) => (id.to_owned(), ConcurrencyCheckMode::Auto),
            None => {
                let id = self.store.generate_id(T::COLLECTION).await;
                entity.set_id(&id);
                (id, ConcurrencyCheckMode::Forced)
            }
        };
        self.store_internal(entity, id, None, mode)
    }

    /// Stores a new entity under `id`. An id ending in `/` or `|` is generated by the server.
    pub fn store_with_id<T: Document>(&mut self, mut entity: T, id: &str) -> Result<Doc<T>, Error> {
        if !is_server_generated(id) {
            entity.set_id(id);
        }
        self.store_internal(entity, id.to_owned(), None, ConcurrencyCheckMode::Auto)
    }

    /// Stores with an expected change vector (forced concurrency check).
    pub fn store_with_change_vector<T: Document>(
        &mut self,
        mut entity: T,
        id: &str,
        change_vector: &str,
    ) -> Result<Doc<T>, Error> {
        entity.set_id(id);
        self.store_internal(
            entity,
            id.to_owned(),
            Some(change_vector.to_owned()),
            ConcurrencyCheckMode::Forced,
        )
    }

    fn store_internal<T: Document>(
        &mut self,
        entity: T,
        id: String,
        change_vector: Option<String>,
        concurrency: ConcurrencyCheckMode,
    ) -> Result<Doc<T>, Error> {
        self.assert_tracking()?;
        let server_generated = is_server_generated(&id);
        let key = id_key(&id);
        if !server_generated {
            // AssertNoNonUniqueInstance
            if self.by_id.contains_key(&key) {
                return Err(Error::NonUniqueObject { id });
            }
            if self.deferred.iter().any(|c| id_key(c.id()) == key) {
                return Err(Error::InvalidOperation(format!(
                    "Can't store document, there is a deferred command registered for this document in the session. Document id: {id}"
                )));
            }
            self.known_missing.remove(&key);
        }
        let doc = Doc::new(entity, (!server_generated).then(|| id.clone()));
        self.seq += 1;
        self.entries.insert(
            doc.key(),
            Entry {
                id,
                change_vector,
                metadata: new_metadata::<T>(),
                metadata_touched: false,
                snapshot: None,
                missing: None,
                ignore_changes: false,
                concurrency,
                deleted: false,
                seq: self.seq,
                entity: doc.cell.clone(),
            },
        );
        if !server_generated {
            self.by_id.insert(key, doc.key());
        }
        Ok(doc)
    }

    fn entry<T: Document>(&self, doc: &Doc<T>) -> Result<&Entry, Error> {
        self.entries.get(&doc.key()).ok_or_else(not_tracked)
    }

    fn entry_mut<T: Document>(&mut self, doc: &Doc<T>) -> Result<&mut Entry, Error> {
        self.entries.get_mut(&doc.key()).ok_or_else(not_tracked)
    }

    /// `Delete<T>(T entity)`
    pub fn delete<T: Document>(&mut self, doc: &Doc<T>) -> Result<(), Error> {
        let entry = self.entry_mut(doc)?;
        entry.deleted = true;
        let key = id_key(&entry.id);
        self.included.remove(&key);
        self.known_missing.insert(key);
        Ok(())
    }

    /// `Delete(string id)`
    pub fn delete_by_id(&mut self, id: &str) -> Result<(), Error> {
        let key = id_key(id);
        let mut change_vector = None;
        if let Some(&entity_key) = self.by_id.get(&key) {
            let entry = &self.entries[&entity_key];
            if entity_changed(entry.snapshot.as_ref(), &entry.document()?, None) {
                return Err(Error::InvalidOperation(
                    "Can't delete changed entity using identifier. Use delete(&doc) instead."
                        .into(),
                ));
            }
            change_vector = entry.change_vector.clone();
            self.entries.remove(&entity_key);
            self.by_id.remove(&key);
        }
        self.known_missing.insert(key);
        let change_vector = if self.options.optimistic_concurrency {
            change_vector
        } else {
            None
        };
        self.deferred.push(Command::Delete {
            id: id.to_owned(),
            change_vector,
        });
        Ok(())
    }

    /// `Defer`
    pub fn defer(&mut self, command: Command) {
        self.deferred.push(command);
    }

    // --- advanced -----------------------------------------------------------------------------

    /// `Evict`: stops tracking. The handle keeps working but is detached from the session.
    pub fn evict<T: Document>(&mut self, doc: &Doc<T>) {
        if let Some(entry) = self.entries.remove(&doc.key()) {
            let key = id_key(&entry.id);
            if self.by_id.get(&key) == Some(&doc.key()) {
                self.by_id.remove(&key);
            }
            if entry.deleted {
                self.known_missing.remove(&key);
            }
        }
    }

    /// `Clear`
    pub fn clear(&mut self) {
        self.entries.clear();
        self.by_id.clear();
        self.included.clear();
        self.known_missing.clear();
        self.deferred.clear();
    }

    /// `IgnoreChangesFor`
    pub fn ignore_changes_for<T: Document>(&mut self, doc: &Doc<T>) -> Result<(), Error> {
        self.entry_mut(doc)?.ignore_changes = true;
        Ok(())
    }

    /// `GetMetadataFor`. Marks the metadata as possibly changed.
    pub fn metadata_for<T: Document>(&mut self, doc: &Doc<T>) -> Result<&mut Metadata, Error> {
        let entry = self.entry_mut(doc)?;
        entry.metadata_touched = true;
        Ok(&mut entry.metadata)
    }

    /// `GetChangeVectorFor`
    pub fn change_vector_for<T: Document>(&self, doc: &Doc<T>) -> Result<Option<String>, Error> {
        Ok(self.entry(doc)?.change_vector.clone())
    }

    /// `Refresh`: reloads from the server and overwrites the entity in place, so every clone
    /// of the handle sees the new value.
    pub async fn refresh<T: Document>(&mut self, doc: &Doc<T>) -> Result<(), Error> {
        let id = self.entry(doc)?.id.clone();
        let result = self
            .store
            .server()
            .get(std::slice::from_ref(&id), &[])
            .await;
        let document = result
            .results
            .into_iter()
            .next()
            .flatten()
            .ok_or_else(|| Error::DocumentDoesNotExist { id: id.clone() })?;
        let (_, change_vector) = id_and_change_vector(&document)?;
        doc.cell.replace(&id, &document)?;
        let missing = missing_for(&document, &*doc.read(), &self.options)?;
        let entry = self.entry_mut(doc)?;
        entry.metadata = metadata_of(&document);
        entry.metadata_touched = false;
        entry.change_vector = change_vector;
        entry.snapshot = Some(document);
        entry.missing = missing;
        Ok(())
    }

    /// `HasChanged(entity)`
    pub fn has_changed<T: Document>(&self, doc: &Doc<T>) -> bool {
        self.entry(doc).is_ok_and(|e| self.entry_changed(e))
    }

    fn entry_changed(&self, entry: &Entry) -> bool {
        if entry.deleted {
            return true;
        }
        if !entry.needs_diff(&self.options) {
            return false;
        }
        // A locked entity may have changed; say so rather than block.
        entry
            .document()
            .map_or(true, |d| entity_changed(entry.snapshot.as_ref(), &d, None))
    }

    /// `HasChanges`
    pub fn has_changes(&self) -> bool {
        !self.deferred.is_empty() || self.entries.values().any(|e| self.entry_changed(e))
    }

    /// `WhatChanged`
    pub fn what_changed(&self) -> Result<HashMap<String, Vec<DocumentsChanges>>, Error> {
        let mut result = HashMap::new();
        for entry in self.entries.values() {
            if let Some(changes) = self.changes_of(entry)? {
                result.insert(entry.id.clone(), changes);
            }
        }
        Ok(result)
    }

    /// `WhatChangedFor(entity)`
    pub fn what_changed_for<T: Document>(
        &self,
        doc: &Doc<T>,
    ) -> Result<Vec<DocumentsChanges>, Error> {
        Ok(self.changes_of(self.entry(doc)?)?.unwrap_or_default())
    }

    fn changes_of(&self, entry: &Entry) -> Result<Option<Vec<DocumentsChanges>>, Error> {
        if entry.deleted {
            return Ok(Some(vec![DocumentsChanges::document(
                ChangeType::DocumentDeleted,
            )]));
        }
        if !entry.needs_diff(&self.options) {
            return Ok(None);
        }
        let mut changes = Vec::new();
        Ok(entity_changed(
            entry.snapshot.as_ref(),
            &entry.document()?,
            Some(&mut changes),
        )
        .then_some(changes))
    }

    /// Number of tracked entities.
    pub fn tracked_count(&self) -> usize {
        self.entries.len()
    }

    // --- save_changes -----------------------------------------------------------------------

    /// `SaveChanges`: one batch with every change, then the snapshots are updated.
    pub async fn save_changes(&mut self) -> Result<(), Error> {
        let mut plan = self.prepare_save()?;
        if plan.commands.is_empty() {
            return Ok(());
        }
        if self.options.no_tracking {
            return Err(Error::InvalidOperation(
                "Cannot execute save_changes when entity tracking is disabled in session.".into(),
            ));
        }
        // The only .await: no entity is locked here, only `plan` is borrowed.
        match self.store.server().batch(&plan.commands).await {
            Ok(results) => {
                self.apply_save(&mut plan, results);
                Ok(())
            }
            Err(e) => {
                self.restore(&plan);
                Err(e)
            }
        }
    }

    fn restore(&mut self, plan: &SavePlan) {
        for key in &plan.taken {
            if let Some(entry) = self.entries.get(key) {
                entry.entity.mark_dirty();
            }
        }
        let deferred = plan.commands[plan.commands.len() - plan.deferred_count..].to_vec();
        let newer = std::mem::replace(&mut self.deferred, deferred);
        self.deferred.extend(newer);
    }

    /// `PrepareForSaveChanges`: deletes, then puts, then deferred commands.
    fn prepare_save(&mut self) -> Result<SavePlan, Error> {
        let mut plan = SavePlan {
            commands: Vec::new(),
            slots: Vec::new(),
            taken: Vec::new(),
            deferred_count: 0,
        };
        let mut keys: Vec<(u64, EntityKey)> =
            self.entries.iter().map(|(k, e)| (e.seq, *k)).collect();
        keys.sort_unstable();

        for &(_, key) in &keys {
            let entry = &self.entries[&key];
            if entry.deleted {
                let change_vector = if self.options.optimistic_concurrency {
                    entry.change_vector.clone()
                } else {
                    None
                };
                plan.commands.push(Command::Delete {
                    id: entry.id.clone(),
                    change_vector,
                });
                plan.slots.push(Slot::Delete(key));
            }
        }

        for &(_, key) in &keys {
            if let Err(e) = self.prepare_put(key, &mut plan) {
                self.restore(&plan);
                return Err(e);
            }
        }

        plan.deferred_count = self.deferred.len();
        for command in self.deferred.drain(..) {
            plan.commands.push(command);
            plan.slots.push(Slot::Deferred);
        }
        Ok(plan)
    }

    fn prepare_put(&mut self, key: EntityKey, plan: &mut SavePlan) -> Result<(), Error> {
        let options = &self.options;
        let handlers = &self.before_store;
        let entry = self.entries.get_mut(&key).expect("key from entries");
        if entry.deleted || entry.ignore_changes || !entry.needs_diff(options) {
            return Ok(());
        }
        if entry.entity.take_dirty() {
            plan.taken.push(key);
        }
        let mut document = entry.document()?;
        if !entity_changed(entry.snapshot.as_ref(), &document, None) {
            return Ok(());
        }
        if !handlers.is_empty() {
            entry
                .entity
                .before_store(&entry.id, &mut entry.metadata, handlers)?;
            document = entry.document()?;
        }
        let change_vector = put_change_vector(
            options.optimistic_concurrency,
            entry.concurrency,
            entry.change_vector.as_deref(),
        );
        plan.commands.push(Command::Put {
            id: entry.id.clone(),
            change_vector,
            document,
        });
        plan.slots.push(Slot::Put(key));
        Ok(())
    }

    /// `BatchOperation.SetResult`
    fn apply_save(&mut self, plan: &mut SavePlan, results: Vec<Value>) {
        let commands = std::mem::take(&mut plan.commands);
        for ((command, slot), result) in commands.into_iter().zip(&plan.slots).zip(results) {
            match (slot, command) {
                (Slot::Put(key), Command::Put { mut document, .. }) => {
                    let Some(entry) = self.entries.get_mut(key) else {
                        continue;
                    };
                    let id = result[meta::ID].as_str().unwrap_or_default().to_owned();
                    let cv = result[meta::CHANGE_VECTOR]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    update_metadata_from_result(&mut entry.metadata, &id, &cv, &result);
                    if let Value::Object(body) = &mut document {
                        body.insert(meta::KEY.into(), Value::Object(entry.metadata.clone()));
                    }
                    entry.snapshot = Some(document);
                    entry.change_vector = Some(cv);
                    entry.metadata_touched = false;
                    if entry.id != id {
                        entry.id = id.clone();
                        entry.entity.assign_id(&id);
                        self.by_id.insert(id_key(&id), *key);
                    }
                    self.known_missing.remove(&id_key(&id));
                }
                (Slot::Delete(key), _) => {
                    if let Some(entry) = self.entries.remove(key) {
                        let id = id_key(&entry.id);
                        self.by_id.remove(&id);
                        self.known_missing.insert(id);
                    }
                }
                (Slot::Deferred, Command::Patch { id, .. }) => self.apply_patch(&id, &result),
                (Slot::Deferred, Command::Delete { id, .. }) => {
                    self.known_missing.insert(id_key(&id));
                }
                _ => {}
            }
        }
    }

    /// `BatchOperation.HandlePatch`: the tracked entity is repopulated from the patched
    /// document, so every holder of the handle sees the patch.
    fn apply_patch(&mut self, id: &str, result: &Value) {
        if result["PatchStatus"] != "Patched" {
            return;
        }
        let Some(&key) = self.by_id.get(&id_key(id)) else {
            return;
        };
        let Some(entry) = self.entries.get_mut(&key) else {
            return;
        };
        let document = result["ModifiedDocument"].clone();
        if entry.entity.replace(&entry.id, &document).is_err() {
            entry.entity.mark_dirty();
        }
        entry.change_vector = result["ChangeVector"].as_str().map(str::to_owned);
        entry.metadata = metadata_of(&document);
        entry.snapshot = Some(document);
    }
}

fn not_tracked() -> Error {
    Error::InvalidOperation("the entity is not associated with the session".into())
}
