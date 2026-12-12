//! Tracked handles (ADR-0001): [`Doc<T>`] and the type-erased view the session keeps of it.
//!
//! The C# session hands out the entity object itself and finds it again by reference
//! (`DocumentsByEntity`). Here the session owns each entity in an `Arc` cell and hands out
//! cloneable handles to it; the cell's address plays the role of the C# object reference.
//!
//! Lock rules:
//! - user code borrows the entity through [`Doc::read`], [`Doc::write`], [`Doc::modify`] and
//!   [`Doc::with`]; these block like any `RwLock`;
//! - the session only ever try-locks an entity, so a guard the user still holds turns into
//!   [`Error::EntityLocked`] instead of a deadlock;
//! - the session never holds a guard across an `.await`. [`DocRef`] and [`DocMut`] are the
//!   std guard types, so clippy's `await_holding_lock` recognizes them in user code, and they
//!   are `!Send`, so holding one across an `.await` in a spawned task doesn't compile.

use super::document::{Document, DocumentDescriptor, entity_type_of};
use crate::documents::conventions::EntityType;
use crate::exceptions::{Error, Result};
use std::any::Any;
use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError, RwLock, RwLockReadGuard, RwLockWriteGuard, TryLockError};

/// A shared borrow of a [`Doc`]'s entity. Don't hold it across an `.await`.
///
/// It is the std guard type on purpose: clippy's `await_holding_lock` lint (warn by default)
/// recognizes only std and parking_lot guards, so a wrapper type would hide the mistake.
pub type DocRef<'a, T> = RwLockReadGuard<'a, T>;

/// An exclusive borrow of a [`Doc`]'s entity. Don't hold it across an `.await`. See
/// [`DocRef`].
pub type DocMut<'a, T> = RwLockWriteGuard<'a, T>;

/// The cell a handle points to.
pub(crate) struct Cell<T> {
    value: RwLock<T>,
    /// Set by `write`/`modify`; lets `save_changes` skip entities nobody borrowed mutably
    /// (ADR-0001's dirty flags).
    dirty: AtomicBool,
    /// The document id, for [`Doc::id`]. The session's `DocumentInfo` is authoritative.
    id: Mutex<Option<String>>,
}

/// A handle to an entity tracked by a [`DocumentSession`](super::DocumentSession).
///
/// Loading the same id twice in a session returns the same handle, and clones share the
/// entity, so a change made through one is seen through all of them and saved by
/// `save_changes`:
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, name: String }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.load::<User>("users/1").await?.expect("exists");
/// user.modify(|u| u.name = "Alicia".to_owned());
/// let again = session.load::<User>("users/1").await?.expect("exists"); // no request
/// assert!(again.ptr_eq(&user));
/// let name = user.read().name.clone(); // copy out what you need before the next `.await`
/// session.save_changes().await?;
/// # Ok(()) }
/// ```
///
/// [`modify`](Self::modify) and [`with`](Self::with) are the usual way in: the closure is
/// synchronous, so the borrow can't span an `.await`. [`read`](Self::read) and
/// [`write`](Self::write) return guards; drop them before awaiting, and never hold one while
/// borrowing the same handle again on the same thread (that deadlocks, like any `RwLock`).
/// The session reports [`Error::EntityLocked`] when it needs an entity a guard still holds.
pub struct Doc<T> {
    cell: Arc<Cell<T>>,
}

impl<T> Clone for Doc<T> {
    fn clone(&self) -> Self {
        Self {
            cell: Arc::clone(&self.cell),
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Doc<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let id = self.id();
        match self.cell.value.try_read() {
            Ok(value) => f
                .debug_struct("Doc")
                .field("id", &id)
                .field("value", &*value)
                .finish(),
            Err(TryLockError::Poisoned(value)) => f
                .debug_struct("Doc")
                .field("id", &id)
                .field("value", &*value.into_inner())
                .finish(),
            Err(TryLockError::WouldBlock) => f
                .debug_struct("Doc")
                .field("id", &id)
                .finish_non_exhaustive(),
        }
    }
}

impl<T> Doc<T> {
    pub(crate) fn new(value: T, id: Option<String>) -> Self {
        Self {
            cell: Arc::new(Cell {
                value: RwLock::new(value),
                dirty: AtomicBool::new(false),
                id: Mutex::new(id),
            }),
        }
    }

    pub(crate) fn from_cell(cell: Arc<Cell<T>>) -> Self {
        Self { cell }
    }

    pub(crate) fn cell(&self) -> &Arc<Cell<T>> {
        &self.cell
    }

    /// The document id. `None` for a document stored with a server-generated id
    /// (`users/` or `users|`) until `save_changes` learns it.
    pub fn id(&self) -> Option<String> {
        lock(&self.cell.id).clone()
    }

    /// Borrows the entity. Blocks while another thread holds a [`write`](Self::write)
    /// guard; deadlocks if this thread holds one.
    pub fn read(&self) -> DocRef<'_, T> {
        self.cell
            .value
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Borrows the entity mutably and marks it changed, so the next `save_changes` compares
    /// it with the stored document. Blocks while another guard exists; deadlocks if this
    /// thread holds one.
    pub fn write(&self) -> DocMut<'_, T> {
        self.cell.dirty.store(true, Ordering::Release);
        self.cell
            .value
            .write()
            .unwrap_or_else(PoisonError::into_inner)
    }

    /// Changes the entity in a closure and returns what the closure returns. The closure is
    /// synchronous, so the borrow can't span an `.await`.
    pub fn modify<R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        f(&mut self.write())
    }

    /// Reads the entity in a closure and returns what the closure returns.
    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        f(&self.read())
    }

    /// A clone of the entity.
    pub fn get(&self) -> T
    where
        T: Clone,
    {
        self.read().clone()
    }

    /// Whether both handles point to the same entity.
    pub fn ptr_eq(&self, other: &Doc<T>) -> bool {
        Arc::ptr_eq(&self.cell, &other.cell)
    }

    /// The entity, if this is the last handle to it: the session dropped it (no-tracking
    /// sessions, [`evict`](super::AdvancedSessionOperations::evict), a dropped session) and
    /// no clone is left. Otherwise the handle comes back.
    pub fn try_into_inner(self) -> std::result::Result<T, Doc<T>> {
        Arc::try_unwrap(self.cell)
            .map(|cell| {
                cell.value
                    .into_inner()
                    .unwrap_or_else(PoisonError::into_inner)
            })
            .map_err(|cell| Doc { cell })
    }

    /// Replaces the entity (try-locks it) and clears the dirty flag (C#'s `Refresh`).
    pub(crate) fn try_replace(&self, value: T, id: &str) -> Result<()> {
        *try_write(&self.cell.value, id, "refresh the entity")? = value;
        self.cell.dirty.store(false, Ordering::Release);
        Ok(())
    }

    /// The key of the entity in the session's maps: the cell's address, stable and unique
    /// while the session holds a clone of the `Arc` (C# keys `DocumentsByEntity` by object
    /// reference).
    pub(crate) fn key(&self) -> EntityKey {
        entity_key(&self.cell)
    }
}

pub(crate) type EntityKey = usize;

pub(crate) fn entity_key<T>(cell: &Arc<Cell<T>>) -> EntityKey {
    Arc::as_ptr(cell).cast::<()>().addr()
}

/// What the session needs from an entity without knowing its type.
pub(crate) trait Tracked: Any + Send + Sync {
    /// The entity's type, with what `#[derive(Document)]` says about it.
    fn entity_type(&self) -> EntityType;
    /// The type's name, for errors.
    fn type_name(&self) -> &'static str;
    /// What `#[derive(Document)]` says about the type.
    fn descriptor(&self) -> DocumentDescriptor;
    /// Whether the entity was borrowed mutably since the flag was last taken.
    fn is_dirty(&self) -> bool;
    /// Clears the dirty flag and returns what it was.
    fn take_dirty(&self) -> bool;
    /// Sets the dirty flag again (after a failed save).
    fn mark_dirty(&self);
    /// Sets the id the handle reports.
    fn set_handle_id(&self, id: Option<&str>);
    /// Sets the handle's id and writes it into the entity's identity field. Runs after the
    /// server accepted a batch, so it doesn't fail: an entity a guard holds keeps its field.
    fn assign_id(&self, id: &str, write_identity: bool);
    /// Serializes the entity (try-locks it).
    fn to_value(&self, id: &str) -> Result<serde_json::Value>;
    /// Calls `f` with the entity (try-locks it).
    fn visit(&self, id: &str, f: &mut dyn FnMut(&(dyn Any + Send + Sync)));
    /// Calls `f` with the entity, mutably (try-locks it).
    fn visit_mut(&self, id: &str, f: &mut dyn FnMut(&mut (dyn Any + Send + Sync))) -> Result<()>;
    /// Replaces the entity with one deserialized from `document` and clears the dirty flag
    /// (C#'s `PopulateEntity`). With `identity`, the id is written into the identity field.
    fn populate(&self, id: &str, document: &serde_json::Value, identity: bool) -> Result<()>;
}

impl<T: Document> Tracked for Cell<T> {
    fn entity_type(&self) -> EntityType {
        entity_type_of::<T>()
    }

    fn type_name(&self) -> &'static str {
        T::DESCRIPTOR
            .type_name
            .unwrap_or(std::any::type_name::<T>())
    }

    fn descriptor(&self) -> DocumentDescriptor {
        T::DESCRIPTOR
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

    fn set_handle_id(&self, id: Option<&str>) {
        *lock(&self.id) = id.map(str::to_owned);
    }

    fn assign_id(&self, id: &str, write_identity: bool) {
        self.set_handle_id(Some(id));
        if !write_identity {
            return;
        }
        if let Ok(mut value) = try_write(&self.value, id, "set the document id") {
            value.set_identity(id);
        }
    }

    fn to_value(&self, id: &str) -> Result<serde_json::Value> {
        let value = try_read(&self.value, id, "serialize the entity")?;
        serde_json::to_value(&*value).map_err(|e| {
            Error::serialization(&format!("the entity {id} ({})", self.type_name()), e)
        })
    }

    fn visit(&self, id: &str, f: &mut dyn FnMut(&(dyn Any + Send + Sync))) {
        if let Ok(value) = try_read(&self.value, id, "read the entity") {
            f(&*value);
        }
    }

    fn visit_mut(&self, id: &str, f: &mut dyn FnMut(&mut (dyn Any + Send + Sync))) -> Result<()> {
        let mut value = try_write(&self.value, id, "run an event handler on the entity")?;
        f(&mut *value);
        Ok(())
    }

    fn populate(&self, id: &str, document: &serde_json::Value, identity: bool) -> Result<()> {
        let mut fresh: T = super::entity_to_json::deserialize_entity(document, id)?;
        if identity {
            fresh.set_identity(id);
        }
        *try_write(&self.value, id, "update the entity")? = fresh;
        self.dirty.store(false, Ordering::Release);
        Ok(())
    }
}

fn try_read<'a, T>(lock: &'a RwLock<T>, id: &str, what: &str) -> Result<RwLockReadGuard<'a, T>> {
    match lock.try_read() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(entity_locked(id, what)),
    }
}

fn try_write<'a, T>(lock: &'a RwLock<T>, id: &str, what: &str) -> Result<RwLockWriteGuard<'a, T>> {
    match lock.try_write() {
        Ok(guard) => Ok(guard),
        Err(TryLockError::Poisoned(poisoned)) => Ok(poisoned.into_inner()),
        Err(TryLockError::WouldBlock) => Err(entity_locked(id, what)),
    }
}

pub(crate) fn entity_locked(id: &str, what: &str) -> Error {
    Error::EntityLocked {
        message: format!(
            "Cannot {what} '{id}': a Doc guard (read() or write()) still borrows it. Drop the guard before calling the session; don't hold one across an .await."
        ),
        id: id.to_owned(),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::{Deserialize, Serialize};

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, crate::Document)]
    struct Item {
        #[serde(default)]
        id: Option<String>,
        name: String,
    }

    fn assert_send_sync<T: Send + Sync>() {}

    #[test]
    fn handles_share_one_entity() {
        assert_send_sync::<Doc<Item>>();
        let doc = Doc::new(Item::default(), Some("items/1".to_owned()));
        let clone = doc.clone();
        assert!(!doc.cell.is_dirty());
        clone.modify(|item| item.name = "a".to_owned());
        assert!(doc.cell.is_dirty());
        assert_eq!(doc.with(|item| item.name.clone()), "a");
        assert_eq!(doc.get().name, "a");
        assert!(doc.ptr_eq(&clone));
        assert_eq!(doc.key(), clone.key());
        assert_eq!(doc.id().as_deref(), Some("items/1"));
        assert!(format!("{doc:?}").contains("items/1"));
        let doc = doc.try_into_inner().expect_err("a clone is alive");
        drop(clone);
        assert_eq!(doc.try_into_inner().expect("last handle").name, "a");
    }

    #[test]
    fn the_session_side_try_locks() {
        let doc = Doc::new(Item::default(), None);
        let tracked: &dyn Tracked = &**doc.cell();
        let guard = doc.write();
        let error = tracked.to_value("items/1").expect_err("locked");
        assert!(matches!(error, Error::EntityLocked { ref id, .. } if id == "items/1"));
        assert!(format!("{doc:?}").contains(".."));
        // Assigning an id never fails; the field is left alone while locked.
        tracked.assign_id("items/1", true);
        drop(guard);
        assert_eq!(doc.id().as_deref(), Some("items/1"));
        assert_eq!(doc.read().id, None);
        tracked.assign_id("items/2", true);
        assert_eq!(doc.read().id.as_deref(), Some("items/2"));

        let read = doc.read();
        assert!(
            tracked.to_value("items/2").is_ok(),
            "shared borrows coexist"
        );
        assert!(tracked.visit_mut("items/2", &mut |_| {}).is_err());
        drop(read);
        tracked
            .populate("items/2", &serde_json::json!({ "name": "b" }), true)
            .expect("populates");
        assert_eq!(doc.read().name, "b");
        assert_eq!(doc.read().id.as_deref(), Some("items/2"));
        assert!(!tracked.take_dirty());
        assert_eq!(tracked.type_name(), std::any::type_name::<Item>());
    }
}
