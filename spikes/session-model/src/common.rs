//! Pieces both designs share: the entity trait, errors, change descriptions, the JSON diff (a
//! port of `Json/BlittableOperation.cs`), preservation of unknown fields, HiLo-style id
//! generation and the `OnBeforeStore` event type.
//!
//! None of this depends on the session design. That is itself a finding: the identity map's
//! *bookkeeping* (snapshots, change vectors, metadata, includes, known-missing ids, deferred
//! commands) ports from C# unchanged in either design. The designs differ only in who owns
//! the entity value.

use std::any::Any;
use std::collections::HashMap;
use std::fmt;
use std::sync::{Arc, Mutex, PoisonError};

use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

use crate::server::FakeServer;

/// Document metadata (`@metadata`), as JSON.
pub type Metadata = Map<String, Value>;

/// Metadata keys, as in `Constants.Documents.Metadata`.
pub mod meta {
    pub const KEY: &str = "@metadata";
    pub const ID: &str = "@id";
    pub const CHANGE_VECTOR: &str = "@change-vector";
    pub const COLLECTION: &str = "@collection";
    pub const LAST_MODIFIED: &str = "@last-modified";
    pub const RUST_TYPE: &str = "Raven-Rust-Type";
}

/// What `#[derive(Document)]` would generate (PLAN §4.4). Implemented by hand in the spike.
pub trait Document: Serialize + DeserializeOwned + Send + Sync + 'static {
    const COLLECTION: &'static str;
    /// The serialized name of the identity field. The session strips it from the document
    /// body and fills it from `@metadata.@id` on load, as C# does with the `Id` property.
    const ID_FIELD: Option<&'static str> = None;

    fn id(&self) -> Option<&str> {
        None
    }

    fn set_id(&mut self, _id: &str) {}
}

#[derive(Debug)]
pub enum Error {
    /// `ConcurrencyException`
    Concurrency {
        id: String,
        expected: Option<String>,
        actual: Option<String>,
    },
    /// `NonUniqueObjectException`
    NonUniqueObject {
        id: String,
    },
    /// `InvalidOperationException` and friends
    InvalidOperation(String),
    /// C#'s `InvalidCastException` from `TrackEntity<T>`: the id is tracked as another type.
    TypeMismatch {
        id: String,
        expected: &'static str,
        actual: &'static str,
    },
    DocumentDoesNotExist {
        id: String,
    },
    /// Design (a) only: the session needed an entity that a `Doc<T>` guard holds.
    EntityLocked {
        id: String,
    },
    Serialization(serde_json::Error),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::Concurrency {
                id,
                expected,
                actual,
            } => write!(
                f,
                "concurrency conflict on '{id}': expected change vector {expected:?}, actual {actual:?}"
            ),
            Error::NonUniqueObject { id } => {
                write!(
                    f,
                    "attempted to associate a different object with id '{id}'"
                )
            }
            Error::InvalidOperation(msg) => f.write_str(msg),
            Error::TypeMismatch {
                id,
                expected,
                actual,
            } => write!(
                f,
                "document '{id}' is tracked as {actual}, but was requested as {expected}"
            ),
            Error::DocumentDoesNotExist { id } => write!(f, "document '{id}' does not exist"),
            Error::EntityLocked { id } => write!(
                f,
                "document '{id}' is borrowed by an outstanding Doc guard; drop it first"
            ),
            Error::Serialization(e) => write!(f, "serialization error: {e}"),
        }
    }
}

impl std::error::Error for Error {}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Serialization(e)
    }
}

/// `ConcurrencyCheckMode`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConcurrencyCheckMode {
    Auto,
    Forced,
    Disabled,
}

#[derive(Debug, Clone)]
pub struct SessionOptions {
    /// `SessionOptions.NoTracking`
    pub no_tracking: bool,
    /// `Advanced.UseOptimisticConcurrency`
    pub optimistic_concurrency: bool,
    /// Design (a) only. When true, `save_changes`, `has_changes` and `what_changed` only
    /// serialize entities that were borrowed mutably (`write`/`modify`) since the last save.
    /// When false, every tracked entity is serialized and diffed, as C# does.
    pub dirty_tracking: bool,
    /// `Conventions.PreserveDocumentPropertiesNotFoundOnModel` (default true in C#).
    pub preserve_missing_properties: bool,
}

impl Default for SessionOptions {
    fn default() -> Self {
        SessionOptions {
            no_tracking: false,
            optimistic_concurrency: false,
            dirty_tracking: true,
            preserve_missing_properties: true,
        }
    }
}

/// `DocumentsChanges.ChangeType`
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeType {
    DocumentDeleted,
    DocumentAdded,
    FieldChanged,
    NewField,
    RemovedField,
    ArrayValueChanged,
    ArrayValueAdded,
    ArrayValueRemoved,
}

/// `DocumentsChanges`
#[derive(Debug, Clone, PartialEq)]
pub struct DocumentsChanges {
    pub field_old_value: Option<Value>,
    pub field_new_value: Option<Value>,
    pub change: ChangeType,
    pub field_name: String,
    pub field_path: String,
}

impl DocumentsChanges {
    pub fn document(change: ChangeType) -> Self {
        DocumentsChanges {
            field_old_value: None,
            field_new_value: None,
            change,
            field_name: String::new(),
            field_path: String::new(),
        }
    }

    pub fn field_full_name(&self) -> String {
        if self.field_path.is_empty() {
            self.field_name.clone()
        } else {
            format!("{}.{}", self.field_path, self.field_name)
        }
    }
}

/// Case-insensitive id key (`DocumentsById` uses `StringComparer.OrdinalIgnoreCase`).
pub fn id_key(id: &str) -> String {
    id.to_lowercase()
}

/// Ids ending in `/` or `|` ask the server to generate the id.
pub fn is_server_generated(id: &str) -> bool {
    id.is_empty() || id.ends_with('/') || id.ends_with('|')
}

// ---------------------------------------------------------------------------------------------
// Change detection: a port of BlittableOperation.EntityChanged / CompareBlittable over
// serde_json::Value.
// ---------------------------------------------------------------------------------------------

const SKIP_REMOVED: [&str; 3] = [meta::LAST_MODIFIED, meta::CHANGE_VECTOR, meta::ID];
const SKIP_NEW: [&str; 4] = [
    meta::LAST_MODIFIED,
    meta::COLLECTION,
    meta::CHANGE_VECTOR,
    meta::ID,
];

/// Returns whether `new` differs from `snapshot`. With `changes`, collects every change;
/// without, returns at the first difference. `snapshot == None` means a new document.
pub fn entity_changed(
    snapshot: Option<&Value>,
    new: &Value,
    changes: Option<&mut Vec<DocumentsChanges>>,
) -> bool {
    match (snapshot, new) {
        (Some(Value::Object(old)), Value::Object(new)) => compare_objects("", old, new, changes),
        _ => {
            if let Some(changes) = changes {
                changes.push(DocumentsChanges::document(ChangeType::DocumentAdded));
            }
            true
        }
    }
}

fn join(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

fn record(
    changes: &mut Option<&mut Vec<DocumentsChanges>>,
    path: &str,
    name: &str,
    new: Option<&Value>,
    old: Option<&Value>,
    change: ChangeType,
) {
    if let Some(changes) = changes.as_deref_mut() {
        changes.push(DocumentsChanges {
            field_old_value: old.cloned(),
            field_new_value: new.cloned(),
            change,
            field_name: name.to_owned(),
            field_path: path.to_owned(),
        });
    }
}

fn compare_objects(
    path: &str,
    old: &Map<String, Value>,
    new: &Map<String, Value>,
    mut changes: Option<&mut Vec<DocumentsChanges>>,
) -> bool {
    let mut changed = false;
    for (name, old_value) in old {
        if new.contains_key(name) || SKIP_REMOVED.contains(&name.as_str()) {
            continue;
        }
        if changes.is_none() {
            return true;
        }
        record(
            &mut changes,
            path,
            name,
            None,
            Some(old_value),
            ChangeType::RemovedField,
        );
        changed = true;
    }
    for (name, new_value) in new {
        if SKIP_NEW.contains(&name.as_str()) {
            continue;
        }
        let Some(old_value) = old.get(name) else {
            if changes.is_none() {
                return true;
            }
            record(
                &mut changes,
                path,
                name,
                Some(new_value),
                None,
                ChangeType::NewField,
            );
            changed = true;
            continue;
        };
        let differs = match (old_value, new_value) {
            (Value::Object(o), Value::Object(n)) => {
                compare_objects(&join(path, name), o, n, changes.as_deref_mut())
            }
            (Value::Array(o), Value::Array(n)) => {
                compare_arrays(&join(path, name), name, o, n, changes.as_deref_mut())
            }
            _ => {
                let differs = !values_equal(old_value, new_value);
                if differs {
                    record(
                        &mut changes,
                        path,
                        name,
                        Some(new_value),
                        Some(old_value),
                        ChangeType::FieldChanged,
                    );
                }
                differs
            }
        };
        if differs {
            if changes.is_none() {
                return true;
            }
            changed = true;
        }
    }
    changed
}

fn compare_arrays(
    path: &str,
    name: &str,
    old: &[Value],
    new: &[Value],
    mut changes: Option<&mut Vec<DocumentsChanges>>,
) -> bool {
    let mut changed = false;
    for (position, (o, n)) in old.iter().zip(new).enumerate() {
        let element_path = format!("{path}[{position}]");
        let differs = match (o, n) {
            (Value::Object(o), Value::Object(n)) => {
                compare_objects(&element_path, o, n, changes.as_deref_mut())
            }
            (Value::Array(o), Value::Array(n)) => {
                compare_arrays(&element_path, name, o, n, changes.as_deref_mut())
            }
            _ => {
                let differs = !values_equal(o, n);
                if differs {
                    record(
                        &mut changes,
                        &element_path,
                        name,
                        Some(n),
                        Some(o),
                        ChangeType::ArrayValueChanged,
                    );
                }
                differs
            }
        };
        if differs {
            if changes.is_none() {
                return true;
            }
            changed = true;
        }
    }
    if old.len() == new.len() {
        return changed;
    }
    if changes.is_none() {
        return true;
    }
    for o in old.iter().skip(new.len()) {
        record(
            &mut changes,
            path,
            name,
            None,
            Some(o),
            ChangeType::ArrayValueRemoved,
        );
    }
    for n in new.iter().skip(old.len()) {
        record(
            &mut changes,
            path,
            name,
            Some(n),
            None,
            ChangeType::ArrayValueAdded,
        );
    }
    true
}

/// Scalars compare by value, numbers numerically: a document written by another client with
/// `"Score": 1` must not look changed because serde writes an `f64` field as `1.0`.
/// (serde_json's own `PartialEq` says `1 != 1.0`.)
fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if let (Some(x), Some(y)) = (x.as_i64(), y.as_i64()) {
                x == y
            } else if let (Some(x), Some(y)) = (x.as_u64(), y.as_u64()) {
                x == y
            } else {
                x.as_f64() == y.as_f64()
            }
        }
        _ => a == b,
    }
}

// ---------------------------------------------------------------------------------------------
// Unknown fields. C# keeps properties that the model doesn't have
// (`PreserveDocumentPropertiesNotFoundOnModel`, `BlittableJsonConverterWithMissingProperties`)
// so that saving a partial model doesn't delete them. serde has no reflection, so we find
// them by comparing the document with a re-serialization of the deserialized entity.
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Default, Clone)]
pub struct Missing {
    fields: Map<String, Value>,
    nested: Vec<(String, Missing)>,
}

/// Fields of `original` that a serde round trip through `T` dropped (recursing into objects).
pub fn find_missing(original: &Map<String, Value>, reserialized: &Value) -> Option<Missing> {
    let Value::Object(reserialized) = reserialized else {
        return None;
    };
    find_missing_in(original, reserialized)
}

fn find_missing_in(
    original: &Map<String, Value>,
    reserialized: &Map<String, Value>,
) -> Option<Missing> {
    let mut missing = Missing::default();
    for (name, value) in original {
        if name == meta::KEY {
            continue;
        }
        match (reserialized.get(name), value) {
            (None, _) => {
                missing.fields.insert(name.clone(), value.clone());
            }
            (Some(Value::Object(r)), Value::Object(o)) => {
                if let Some(nested) = find_missing_in(o, r) {
                    missing.nested.push((name.clone(), nested));
                }
            }
            _ => {}
        }
    }
    (!missing.fields.is_empty() || !missing.nested.is_empty()).then_some(missing)
}

pub fn merge_missing(target: &mut Map<String, Value>, missing: &Missing) {
    for (name, value) in &missing.fields {
        target.entry(name.clone()).or_insert_with(|| value.clone());
    }
    for (name, nested) in &missing.nested {
        if let Some(Value::Object(t)) = target.get_mut(name) {
            merge_missing(t, nested);
        }
    }
}

/// Serializes an entity to the document body: strips the identity field and puts back the
/// fields the model doesn't know.
pub fn serialize_body<T: Document>(
    entity: &T,
    missing: Option<&Missing>,
) -> Result<Map<String, Value>, Error> {
    let Value::Object(mut body) = serde_json::to_value(entity)? else {
        return Err(Error::InvalidOperation(format!(
            "{} must serialize to a JSON object",
            std::any::type_name::<T>()
        )));
    };
    if let Some(field) = T::ID_FIELD {
        body.remove(field);
    }
    if let Some(missing) = missing {
        merge_missing(&mut body, missing);
    }
    Ok(body)
}

/// Deserializes a document (body plus `@metadata`) into `T` and sets its id.
pub fn deserialize_entity<T: Document>(document: &Value, id: &str) -> Result<T, Error> {
    let mut entity = T::deserialize(document)?;
    entity.set_id(id);
    Ok(entity)
}

/// The unknown fields of a stored document for `T`, if the convention asks for them.
pub fn missing_for<T: Document>(
    document: &Value,
    entity: &T,
    options: &SessionOptions,
) -> Result<Option<Missing>, Error> {
    if !options.preserve_missing_properties {
        return Ok(None);
    }
    let Value::Object(original) = document else {
        return Ok(None);
    };
    Ok(find_missing(original, &serde_json::to_value(entity)?))
}

pub fn with_metadata(mut body: Map<String, Value>, metadata: &Metadata) -> Value {
    body.insert(meta::KEY.to_owned(), Value::Object(metadata.clone()));
    Value::Object(body)
}

pub fn metadata_of(document: &Value) -> Metadata {
    match document.get(meta::KEY) {
        Some(Value::Object(m)) => m.clone(),
        _ => Metadata::new(),
    }
}

pub fn id_and_change_vector(document: &Value) -> Result<(String, Option<String>), Error> {
    let metadata = document
        .get(meta::KEY)
        .ok_or_else(|| Error::InvalidOperation("document must have metadata".into()))?;
    let id = metadata
        .get(meta::ID)
        .and_then(Value::as_str)
        .ok_or_else(|| Error::InvalidOperation("document must have an id".into()))?;
    let cv = metadata
        .get(meta::CHANGE_VECTOR)
        .and_then(Value::as_str)
        .map(str::to_owned);
    Ok((id.to_owned(), cv))
}

pub fn new_metadata<T: Document>() -> Metadata {
    let mut metadata = Metadata::new();
    metadata.insert(meta::COLLECTION.into(), T::COLLECTION.into());
    metadata.insert(meta::RUST_TYPE.into(), std::any::type_name::<T>().into());
    metadata
}

/// Applies a batch PUT/PATCH result to the session's copy of the metadata.
pub fn update_metadata_from_result(metadata: &mut Metadata, id: &str, cv: &str, result: &Value) {
    metadata.insert(meta::ID.into(), id.into());
    metadata.insert(meta::CHANGE_VECTOR.into(), cv.into());
    for key in [meta::LAST_MODIFIED, meta::COLLECTION] {
        if let Some(v) = result.get(key) {
            metadata.insert(key.into(), v.clone());
        }
    }
}

/// The change vector to send with a PUT (`PrepareForEntitiesPuts`).
pub fn put_change_vector(
    optimistic: bool,
    mode: ConcurrencyCheckMode,
    change_vector: Option<&str>,
) -> Option<String> {
    if optimistic {
        // "if the user didn't provide a change vector, we'll test for an empty one"
        (mode != ConcurrencyCheckMode::Disabled).then(|| change_vector.unwrap_or("").to_owned())
    } else if mode == ConcurrencyCheckMode::Forced {
        change_vector.map(str::to_owned)
    } else {
        None
    }
}

/// Values of top-level include paths (`IncludesUtil`, simplified to plain property names).
pub fn include_ids(document: &Value, paths: &[String]) -> Vec<String> {
    paths
        .iter()
        .filter_map(|p| document.get(p).and_then(Value::as_str).map(str::to_owned))
        .collect()
}

// ---------------------------------------------------------------------------------------------
// The document store: the server connection plus a HiLo id generator.
// ---------------------------------------------------------------------------------------------

#[derive(Clone)]
pub struct Store {
    server: FakeServer,
    hilo: Arc<Mutex<HashMap<String, (u64, u64)>>>,
}

impl Store {
    pub fn new(server: FakeServer) -> Self {
        Store {
            server,
            hilo: Arc::default(),
        }
    }

    pub fn server(&self) -> &FakeServer {
        &self.server
    }

    /// `HiLoIdGenerator`: hands out ids from a range reserved on the server.
    pub async fn generate_id(&self, collection: &str) -> String {
        loop {
            {
                let mut ranges = self.hilo.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some((next, max)) = ranges.get_mut(collection)
                    && *next <= *max
                {
                    let id = *next;
                    *next += 1;
                    return format!("{}/{id}-A", collection.to_lowercase());
                }
            } // the guard is dropped before the .await below (clippy: await_holding_lock)
            let range = self.server.next_hilo_range(collection).await;
            self.hilo
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .insert(collection.to_owned(), range);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Events
// ---------------------------------------------------------------------------------------------

/// `BeforeStoreEventArgs`. The entity is type-erased: the handler downcasts.
pub struct BeforeStoreEvent<'a> {
    id: &'a str,
    entity: &'a mut dyn Any,
    metadata: &'a mut Metadata,
}

impl<'a> BeforeStoreEvent<'a> {
    pub fn new(id: &'a str, entity: &'a mut dyn Any, metadata: &'a mut Metadata) -> Self {
        BeforeStoreEvent {
            id,
            entity,
            metadata,
        }
    }

    pub fn document_id(&self) -> &str {
        self.id
    }

    pub fn entity<T: 'static>(&self) -> Option<&T> {
        self.entity.downcast_ref()
    }

    pub fn entity_mut<T: 'static>(&mut self) -> Option<&mut T> {
        self.entity.downcast_mut()
    }

    pub fn metadata_mut(&mut self) -> &mut Metadata {
        self.metadata
    }
}

pub type BeforeStoreHandler = Arc<dyn Fn(&mut BeforeStoreEvent<'_>) + Send + Sync>;
