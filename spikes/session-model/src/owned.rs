//! Design (b): owned values.
//!
//! `load::<T>` returns a plain `T`. The session keeps the JSON snapshot (for change detection
//! and the change vector) but not the entity. To update, call `store(&mut value)` again: it
//! serializes the value right away into a pending body. `save_changes` diffs pending bodies
//! against snapshots and sends one batch.
//!
//! There is no entity identity: loading twice gives two independent values. The identity map is
//! JSON-only, so no `dyn Any` is stored; the one place that needs `T` after `store()` returns
//! (`OnBeforeStore`) gets it through a monomorphized function pointer captured at `store()`.

use std::any::type_name;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde_json::{Map, Value};

use crate::common::{
    BeforeStoreEvent, BeforeStoreHandler, ChangeType, ConcurrencyCheckMode, Document,
    DocumentsChanges, Error, Metadata, Missing, SessionOptions, Store, deserialize_entity,
    entity_changed, id_and_change_vector, id_key, include_ids, is_server_generated, meta,
    metadata_of, missing_for, new_metadata, put_change_vector, serialize_body,
    update_metadata_from_result, with_metadata,
};
use crate::server::Command;

/// Runs `OnBeforeStore` on a pending body for one concrete `T`.
type BeforeStoreFn = fn(
    &mut Map<String, Value>,
    &str,
    &mut Metadata,
    &[BeforeStoreHandler],
    Option<&Missing>,
) -> Result<(), Error>;

/// Type-erased operations on the pending body, captured when `store::<T>` is called.
#[derive(Clone, Copy)]
struct TypeOps {
    name: &'static str,
    before_store: BeforeStoreFn,
}

fn ops<T: Document>() -> TypeOps {
    TypeOps {
        name: type_name::<T>(),
        before_store: before_store_typed::<T>,
    }
}

/// Runs `OnBeforeStore` on a pending body: JSON → T → handlers → JSON.
fn before_store_typed<T: Document>(
    body: &mut Map<String, Value>,
    id: &str,
    metadata: &mut Metadata,
    handlers: &[BeforeStoreHandler],
    missing: Option<&Missing>,
) -> Result<(), Error> {
    let mut entity: T = deserialize_entity(&Value::Object(std::mem::take(body)), id)?;
    for handler in handlers {
        handler(&mut BeforeStoreEvent::new(id, &mut entity, metadata));
    }
    *body = serialize_body(&entity, missing)?;
    Ok(())
}

struct Entry {
    id: String,
    change_vector: Option<String>,
    metadata: Metadata,
    snapshot: Option<Value>,
    missing: Option<Missing>,
    /// The body serialized by the last `store()`; what will be saved.
    pending: Option<Map<String, Value>>,
    ops: Option<TypeOps>,
    ignore_changes: bool,
    concurrency: ConcurrencyCheckMode,
    deleted: bool,
    seq: u64,
}

impl Entry {
    fn pending_document(&self) -> Option<Value> {
        self.pending
            .as_ref()
            .map(|body| with_metadata(body.clone(), &self.metadata))
    }

    /// The document as the session currently sees it (pending store, else snapshot).
    fn current(&self) -> Option<Value> {
        self.pending_document().or_else(|| self.snapshot.clone())
    }
}

enum Slot {
    Put(String),
    Delete(String),
    Deferred,
}

pub struct Session {
    store: Store,
    options: SessionOptions,
    /// Keyed by id (lowercase), or by a temporary key for server-generated ids.
    entries: HashMap<String, Entry>,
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
            included: HashMap::new(),
            known_missing: HashSet::new(),
            deferred: Vec::new(),
            before_store: Vec::new(),
            seq: 0,
        }
    }

    pub fn on_before_store(
        &mut self,
        handler: impl Fn(&mut BeforeStoreEvent<'_>) + Send + Sync + 'static,
    ) {
        self.before_store.push(Arc::new(handler));
    }

    // --- loading ----------------------------------------------------------------------------

    pub async fn load<T: Document>(&mut self, id: &str) -> Result<Option<T>, Error> {
        self.load_with_includes(id, &[]).await
    }

    pub async fn load_with_includes<T: Document>(
        &mut self,
        id: &str,
        includes: &[&str],
    ) -> Result<Option<T>, Error> {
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
                if !self.options.no_tracking {
                    self.known_missing.insert(id_key(id));
                }
                Ok(None)
            }
        }
    }

    fn local<T: Document>(
        &mut self,
        id: &str,
        includes: &[String],
    ) -> Result<Option<Option<T>>, Error> {
        let key = id_key(id);
        if self.known_missing.contains(&key) {
            return Ok(Some(None));
        }
        let document = match self.entries.get(&key) {
            Some(entry) => entry.current(),
            None => self.included.get(&key).cloned(),
        };
        let Some(document) = document else {
            return Ok(None);
        };
        if !include_ids(&document, includes)
            .iter()
            .all(|i| self.is_loaded(i))
        {
            return Ok(None);
        }
        self.track(document).map(|t| Some(Some(t)))
    }

    pub fn is_loaded(&self, id: &str) -> bool {
        let key = id_key(id);
        self.entries.contains_key(&key)
            || self.included.contains_key(&key)
            || self.known_missing.contains(&key)
    }

    /// Registers the snapshot (unless the id is already tracked, in which case the session's
    /// current state wins over the server's) and returns a fresh copy.
    fn track<T: Document>(&mut self, document: Value) -> Result<T, Error> {
        let (id, change_vector) = id_and_change_vector(&document)?;
        if self.options.no_tracking {
            return deserialize_entity(&document, &id);
        }
        let key = id_key(&id);
        if let Some(entry) = self.entries.get(&key) {
            let current = entry.current().expect("tracked entries have a document");
            return deserialize_entity(&current, &id);
        }
        self.included.remove(&key);
        let entity: T = deserialize_entity(&document, &id)?;
        let missing = missing_for(&document, &entity, &self.options)?;
        self.seq += 1;
        self.entries.insert(
            key,
            Entry {
                id,
                change_vector,
                metadata: metadata_of(&document),
                snapshot: Some(document),
                missing,
                pending: None,
                ops: None,
                ignore_changes: false,
                concurrency: ConcurrencyCheckMode::Auto,
                deleted: false,
                seq: self.seq,
            },
        );
        Ok(entity)
    }

    fn register_includes(&mut self, includes: Map<String, Value>) {
        if self.options.no_tracking {
            return;
        }
        for (id, document) in includes {
            let key = id_key(&id);
            if document.is_null() {
                self.known_missing.insert(key);
            } else if !self.entries.contains_key(&key) {
                self.included.insert(key, document);
            }
        }
    }

    pub async fn query<T: Document>(
        &mut self,
        filter: Option<(&str, Value)>,
    ) -> Result<Vec<T>, Error> {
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

    /// Stores (inserts or updates) `entity`. Without an id on the entity, a HiLo id is
    /// generated and written back. Returns the id.
    pub async fn store<T: Document>(&mut self, entity: &mut T) -> Result<String, Error> {
        self.assert_tracking()?;
        let (id, mode) = match entity.id() {
            Some(id) => (id.to_owned(), ConcurrencyCheckMode::Auto),
            None => {
                let id = self.store.generate_id(T::COLLECTION).await;
                entity.set_id(&id);
                (id, ConcurrencyCheckMode::Forced)
            }
        };
        self.store_internal(entity, &id, None, mode)?;
        Ok(id)
    }

    /// Stores `entity` under `id` (needed for types without an id field). An id ending in `/`
    /// or `|` is generated by the server, and can't be written back into `entity`.
    pub fn store_with_id<T: Document>(&mut self, entity: &mut T, id: &str) -> Result<(), Error> {
        if !is_server_generated(id) {
            entity.set_id(id);
        }
        self.store_internal(entity, id, None, ConcurrencyCheckMode::Auto)
    }

    pub fn store_with_change_vector<T: Document>(
        &mut self,
        entity: &mut T,
        id: &str,
        change_vector: &str,
    ) -> Result<(), Error> {
        entity.set_id(id);
        self.store_internal(
            entity,
            id,
            Some(change_vector.to_owned()),
            ConcurrencyCheckMode::Forced,
        )
    }

    fn store_internal<T: Document>(
        &mut self,
        entity: &T,
        id: &str,
        change_vector: Option<String>,
        concurrency: ConcurrencyCheckMode,
    ) -> Result<(), Error> {
        self.assert_tracking()?;
        let key = if is_server_generated(id) {
            self.seq += 1;
            format!("\0new/{}", self.seq)
        } else {
            id_key(id)
        };
        if let Some(entry) = self.entries.get_mut(&key) {
            // No NonUniqueObjectException is possible: storing a value for a tracked id is
            // exactly how an update is expressed in this design.
            if entry.deleted {
                return Err(Error::InvalidOperation(format!(
                    "Can't store object, it was already deleted in this session. Document id: {id}"
                )));
            }
            entry.pending = Some(serialize_body(entity, entry.missing.as_ref())?);
            entry.ops = Some(ops::<T>());
            if change_vector.is_some() {
                entry.change_vector = change_vector;
                entry.concurrency = concurrency;
            }
            return Ok(());
        }
        if self.deferred.iter().any(|c| id_key(c.id()) == key) {
            return Err(Error::InvalidOperation(format!(
                "Can't store document, there is a deferred command registered for this document in the session. Document id: {id}"
            )));
        }
        self.known_missing.remove(&key);
        // An included document becomes a tracked one with a snapshot.
        let (snapshot, metadata, missing, cv) = match self.included.remove(&key) {
            Some(document) => {
                let (_, cv) = id_and_change_vector(&document)?;
                let parsed: T = deserialize_entity(&document, id)?;
                let missing = missing_for(&document, &parsed, &self.options)?;
                let metadata = metadata_of(&document);
                (Some(document), metadata, missing, cv)
            }
            None => (None, new_metadata::<T>(), None, None),
        };
        self.seq += 1;
        self.entries.insert(
            key,
            Entry {
                id: id.to_owned(),
                change_vector: change_vector.or(cv),
                metadata,
                pending: Some(serialize_body(entity, missing.as_ref())?),
                snapshot,
                missing,
                ops: Some(ops::<T>()),
                ignore_changes: false,
                concurrency,
                deleted: false,
                seq: self.seq,
            },
        );
        Ok(())
    }

    /// Deletes by id. A tracked document is deleted with its known change vector.
    pub fn delete(&mut self, id: &str) -> Result<(), Error> {
        let key = id_key(id);
        match self.entries.get_mut(&key) {
            Some(entry) => entry.deleted = true,
            None => self.deferred.push(Command::Delete {
                id: id.to_owned(),
                change_vector: None,
            }),
        }
        self.included.remove(&key);
        self.known_missing.insert(key);
        Ok(())
    }

    pub fn defer(&mut self, command: Command) {
        self.deferred.push(command);
    }

    // --- advanced -----------------------------------------------------------------------------

    pub fn evict(&mut self, id: &str) {
        let key = id_key(id);
        if let Some(entry) = self.entries.remove(&key)
            && entry.deleted
        {
            self.known_missing.remove(&key);
        }
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.included.clear();
        self.known_missing.clear();
        self.deferred.clear();
    }

    pub fn ignore_changes_for(&mut self, id: &str) -> Result<(), Error> {
        self.entry_mut(id)?.ignore_changes = true;
        Ok(())
    }

    /// Metadata changes are part of the document, so they need a pending body to compare
    /// against; without one, the snapshot's body is used.
    pub fn metadata_for(&mut self, id: &str) -> Result<&mut Metadata, Error> {
        let entry = self.entry_mut(id)?;
        if entry.pending.is_none()
            && let Some(Value::Object(snapshot)) = &entry.snapshot
        {
            let mut body = snapshot.clone();
            body.remove(meta::KEY);
            entry.pending = Some(body);
        }
        Ok(&mut entry.metadata)
    }

    pub fn change_vector_for(&self, id: &str) -> Result<Option<String>, Error> {
        Ok(self.entry(id)?.change_vector.clone())
    }

    fn entry(&self, id: &str) -> Result<&Entry, Error> {
        self.entries.get(&id_key(id)).ok_or_else(not_tracked)
    }

    fn entry_mut(&mut self, id: &str) -> Result<&mut Entry, Error> {
        self.entries.get_mut(&id_key(id)).ok_or_else(not_tracked)
    }

    /// `Refresh`: reloads from the server, drops any pending store, and returns the new value.
    /// Other copies the caller holds are not updated.
    pub async fn refresh<T: Document>(&mut self, id: &str) -> Result<T, Error> {
        self.entry(id)?;
        let result = self.store.server().get(&[id.to_owned()], &[]).await;
        let document = result
            .results
            .into_iter()
            .next()
            .flatten()
            .ok_or_else(|| Error::DocumentDoesNotExist { id: id.to_owned() })?;
        let (real_id, change_vector) = id_and_change_vector(&document)?;
        let entity: T = deserialize_entity(&document, &real_id)?;
        let missing = missing_for(&document, &entity, &self.options)?;
        let entry = self.entry_mut(id)?;
        entry.metadata = metadata_of(&document);
        entry.change_vector = change_vector;
        entry.snapshot = Some(document);
        entry.missing = missing;
        entry.pending = None;
        Ok(entity)
    }

    fn entry_changed(entry: &Entry) -> bool {
        entry.deleted
            || entry
                .pending_document()
                .is_some_and(|d| entity_changed(entry.snapshot.as_ref(), &d, None))
    }

    /// Only stored values count: a loaded value that was mutated but not stored again is
    /// invisible to the session.
    pub fn has_changes(&self) -> bool {
        !self.deferred.is_empty() || self.entries.values().any(Self::entry_changed)
    }

    pub fn has_changed(&self, id: &str) -> bool {
        self.entry(id).is_ok_and(Self::entry_changed)
    }

    pub fn what_changed(&self) -> HashMap<String, Vec<DocumentsChanges>> {
        self.entries
            .values()
            .filter_map(|e| Self::changes_of(e).map(|c| (e.id.clone(), c)))
            .collect()
    }

    pub fn what_changed_for(&self, id: &str) -> Vec<DocumentsChanges> {
        self.entry(id)
            .ok()
            .and_then(Self::changes_of)
            .unwrap_or_default()
    }

    fn changes_of(entry: &Entry) -> Option<Vec<DocumentsChanges>> {
        if entry.deleted {
            return Some(vec![DocumentsChanges::document(
                ChangeType::DocumentDeleted,
            )]);
        }
        let document = entry.pending_document()?;
        let mut changes = Vec::new();
        entity_changed(entry.snapshot.as_ref(), &document, Some(&mut changes)).then_some(changes)
    }

    pub fn tracked_count(&self) -> usize {
        self.entries.len()
    }

    /// The type a pending store was made with (diagnostics only).
    pub fn pending_type(&self, id: &str) -> Option<&'static str> {
        self.entry(id).ok()?.ops.map(|o| o.name)
    }

    // --- save_changes -----------------------------------------------------------------------

    pub async fn save_changes(&mut self) -> Result<(), Error> {
        let (commands, slots, deferred_count) = self.prepare_save()?;
        if commands.is_empty() {
            return Ok(());
        }
        if self.options.no_tracking {
            return Err(Error::InvalidOperation(
                "Cannot execute save_changes when entity tracking is disabled in session.".into(),
            ));
        }
        match self.store.server().batch(&commands).await {
            Ok(results) => {
                self.apply_save(commands, &slots, results);
                Ok(())
            }
            Err(e) => {
                let deferred = commands[commands.len() - deferred_count..].to_vec();
                let newer = std::mem::replace(&mut self.deferred, deferred);
                self.deferred.extend(newer);
                Err(e)
            }
        }
    }

    fn prepare_save(&mut self) -> Result<(Vec<Command>, Vec<Slot>, usize), Error> {
        let mut commands = Vec::new();
        let mut slots = Vec::new();
        let mut keys: Vec<(u64, String)> = self
            .entries
            .iter()
            .map(|(k, e)| (e.seq, k.clone()))
            .collect();
        keys.sort_unstable();

        for (_, key) in &keys {
            let entry = &self.entries[key];
            if entry.deleted {
                let change_vector = if self.options.optimistic_concurrency {
                    entry.change_vector.clone()
                } else {
                    None
                };
                commands.push(Command::Delete {
                    id: entry.id.clone(),
                    change_vector,
                });
                slots.push(Slot::Delete(key.clone()));
            }
        }

        for (_, key) in &keys {
            let entry = self.entries.get_mut(key).expect("key from entries");
            if entry.deleted || entry.ignore_changes {
                continue;
            }
            let Some(mut document) = entry.pending_document() else {
                continue;
            };
            if !entity_changed(entry.snapshot.as_ref(), &document, None) {
                continue;
            }
            if !self.before_store.is_empty()
                && let (Some(ops), Some(body)) = (entry.ops, entry.pending.as_mut())
            {
                (ops.before_store)(
                    body,
                    &entry.id,
                    &mut entry.metadata,
                    &self.before_store,
                    entry.missing.as_ref(),
                )?;
                document = entry.pending_document().expect("pending was just set");
            }
            commands.push(Command::Put {
                id: entry.id.clone(),
                change_vector: put_change_vector(
                    self.options.optimistic_concurrency,
                    entry.concurrency,
                    entry.change_vector.as_deref(),
                ),
                document,
            });
            slots.push(Slot::Put(key.clone()));
        }

        let deferred_count = self.deferred.len();
        for command in self.deferred.drain(..) {
            commands.push(command);
            slots.push(Slot::Deferred);
        }
        Ok((commands, slots, deferred_count))
    }

    fn apply_save(&mut self, commands: Vec<Command>, slots: &[Slot], results: Vec<Value>) {
        for ((command, slot), result) in commands.into_iter().zip(slots).zip(results) {
            match (slot, command) {
                (Slot::Put(key), Command::Put { mut document, .. }) => {
                    let Some(mut entry) = self.entries.remove(key) else {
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
                    entry.pending = None;
                    entry.change_vector = Some(cv);
                    // A server-generated id is only known now, and only to the session: the
                    // caller's value still has the prefix.
                    entry.id = id.clone();
                    self.known_missing.remove(&id_key(&id));
                    self.entries.insert(id_key(&id), entry);
                }
                (Slot::Delete(key), _) => {
                    self.entries.remove(key);
                    self.known_missing.insert(key.clone());
                }
                (Slot::Deferred, Command::Patch { id, .. }) => self.apply_patch(&id, &result),
                (Slot::Deferred, Command::Delete { id, .. }) => {
                    self.known_missing.insert(id_key(&id));
                }
                _ => {}
            }
        }
    }

    /// The snapshot is updated, but the caller's copies can't be: they are now stale, and
    /// storing one again would revert the patch.
    fn apply_patch(&mut self, id: &str, result: &Value) {
        if result["PatchStatus"] != "Patched" {
            return;
        }
        let Some(entry) = self.entries.get_mut(&id_key(id)) else {
            return;
        };
        let document = result["ModifiedDocument"].clone();
        entry.change_vector = result["ChangeVector"].as_str().map(str::to_owned);
        entry.metadata = metadata_of(&document);
        entry.snapshot = Some(document);
        entry.pending = None;
    }
}

fn not_tracked() -> Error {
    Error::InvalidOperation("the document is not tracked by the session".into())
}
