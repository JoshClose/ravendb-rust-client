//! Port of `IMetadataDictionary` (`Raven.Client/Documents/Session/IMetadataDictionary.cs`)
//! and `MetadataAsDictionary` (`Raven.Client/Json/MetadataAsDictionary.cs`).
//!
//! C# wraps the metadata in dictionary objects: every nested JSON object becomes its own
//! `MetadataAsDictionary` with a link to its parent, and a change marks the whole chain up
//! to the root as changed. Rust keeps the metadata as the JSON it is, a
//! `serde_json::Map<String, Value>`, wherever C# has an `IMetadataDictionary` (the session,
//! revisions, subscription items, stream results, events, compare-exchange values):
//!
//! - [`MetadataExt`] is `IMetadataDictionary`: the typed getters (`GetString`, `GetLong`,
//!   `GetBoolean`, `GetDouble`, `GetObject`, `GetObjects`) for any metadata map. A nested
//!   object is a map too, so it has the same getters, to any depth. The dictionary
//!   operations (`insert`, `remove`, `contains_key`, `keys`, `iter`, `len`, …) are the
//!   map's own.
//! - [`MetadataDictionary`] is the `MetadataAsDictionary` the session hands out from
//!   `GetMetadataFor`: a view of a tracked document's metadata that records changes, also
//!   those made to nested objects, which are reached through it
//!   ([`get_object_mut`](MetadataDictionary::get_object_mut),
//!   [`get_objects_mut`](MetadataDictionary::get_objects_mut)).
//!
//! What isn't ported, and why it makes no difference:
//!
//! - **Per-dictionary dirty flags.** C#'s `Changed` only decides whether
//!   `UpdateMetadataModifications` copies the dictionary back into the document's metadata
//!   before `EntityChanged` compares the documents. This view writes straight into the
//!   tracked metadata, so there is nothing to copy back, and `save_changes`,
//!   `has_changes` and `what_changed` compare the JSON as C# does. One flag per document
//!   remains ([`is_changed`](MetadataDictionary::is_changed)): it tells the default
//!   dirty-flag change tracking which documents to compare.
//! - **Lazy materialisation** of the blittable source: the metadata is already parsed.
//! - **The stale instance.** C# drops its `MetadataInstance` when a save completes, so a
//!   dictionary obtained before `SaveChanges` no longer reaches the session afterwards. The
//!   view borrows the session, so it can't be kept across `save_changes` at all.
//!
//! One C# behavior is deliberately left out: changing a dictionary that sits in an array
//! (`GetObjects(key)[i]["x"] = …`) replaces the whole array with that one dictionary there,
//! because every element is created with the array's key as its parent key
//! (`MetadataAsDictionary.ConvertValue` and `MarkChanged`). Here the element changes in
//! place.

use crate::constants::documents::metadata as keys;
use serde_json::{Map, Value};
use std::fmt;
use std::ops::{Deref, DerefMut};

mod sealed {
    pub trait Sealed {}
    impl Sealed for serde_json::Map<String, serde_json::Value> {}
}

/// Port of `IMetadataDictionary`: typed getters for a metadata map.
///
/// Metadata is a `serde_json::Map<String, Value>` everywhere in this crate: the `@metadata`
/// of a revision, of a subscription item or of a stream result, the metadata an event
/// handler sees, the metadata of a compare-exchange value, and the nested objects inside
/// any of them. This trait (in the [prelude](crate::prelude)) adds the getters C# has on
/// `IMetadataDictionary` to all of them; inserting, removing, iterating and the rest are the
/// map's own methods. [`MetadataDictionary`], the session's tracked view, has the same
/// getters built in.
///
/// Each getter returns `None` when the key is missing or holds another JSON type (C# throws
/// `KeyNotFoundException` for a missing key and converts between types with `Convert`).
///
/// ```
/// use ravendb_client::documents::session::MetadataExt;
/// use serde_json::json;
///
/// let metadata = json!({
///     "@collection": "Orders",
///     "@spatial": { "Distance": 48.99 },
///     "@attachments": [{ "Name": "invoice.pdf", "Size": 1024 }],
/// });
/// let metadata = metadata.as_object().expect("an object");
///
/// assert_eq!(metadata.get_string("@collection"), Some("Orders"));
/// let spatial = metadata.get_object("@spatial").expect("an object");
/// assert_eq!(spatial.get_f64("Distance"), Some(48.99));
/// let attachments = metadata.get_objects("@attachments").expect("objects");
/// assert_eq!(attachments[0].get_i64("Size"), Some(1024));
/// assert_eq!(metadata.get_string("Missing"), None);
/// ```
///
/// The trait is sealed: it is implemented for `serde_json::Map<String, Value>` only.
pub trait MetadataExt: sealed::Sealed {
    /// A string value (C#'s `GetString`).
    fn get_string(&self, key: &str) -> Option<&str>;

    /// A boolean value (C#'s `GetBoolean`).
    fn get_bool(&self, key: &str) -> Option<bool>;

    /// An integer value (C#'s `GetLong`). `None` for a number with a fraction or outside
    /// `i64`.
    fn get_i64(&self, key: &str) -> Option<i64>;

    /// A number as a float (C#'s `GetDouble`); integers convert.
    fn get_f64(&self, key: &str) -> Option<f64>;

    /// A nested object (C#'s `GetObject`), which has these getters too.
    fn get_object(&self, key: &str) -> Option<&Map<String, Value>>;

    /// A nested object, to change it.
    fn get_object_mut(&mut self, key: &str) -> Option<&mut Map<String, Value>>;

    /// An array of any values, such as the names in `@counters`.
    fn get_array(&self, key: &str) -> Option<&Vec<Value>>;

    /// An array of objects (C#'s `GetObjects`), such as `@attachments`. `None` when the
    /// value isn't an array or one of its elements isn't an object.
    fn get_objects(&self, key: &str) -> Option<Vec<&Map<String, Value>>>;

    /// An array of objects, to change them. `None` when the value isn't an array or one of
    /// its elements isn't an object.
    fn get_objects_mut(&mut self, key: &str) -> Option<Vec<&mut Map<String, Value>>>;
}

impl MetadataExt for Map<String, Value> {
    fn get_string(&self, key: &str) -> Option<&str> {
        self.get(key).and_then(Value::as_str)
    }

    fn get_bool(&self, key: &str) -> Option<bool> {
        self.get(key).and_then(Value::as_bool)
    }

    fn get_i64(&self, key: &str) -> Option<i64> {
        self.get(key).and_then(Value::as_i64)
    }

    fn get_f64(&self, key: &str) -> Option<f64> {
        self.get(key).and_then(Value::as_f64)
    }

    fn get_object(&self, key: &str) -> Option<&Map<String, Value>> {
        self.get(key).and_then(Value::as_object)
    }

    fn get_object_mut(&mut self, key: &str) -> Option<&mut Map<String, Value>> {
        self.get_mut(key).and_then(Value::as_object_mut)
    }

    fn get_array(&self, key: &str) -> Option<&Vec<Value>> {
        self.get(key).and_then(Value::as_array)
    }

    fn get_objects(&self, key: &str) -> Option<Vec<&Map<String, Value>>> {
        self.get_array(key)?.iter().map(Value::as_object).collect()
    }

    fn get_objects_mut(&mut self, key: &str) -> Option<Vec<&mut Map<String, Value>>> {
        self.get_mut(key)
            .and_then(Value::as_array_mut)?
            .iter_mut()
            .map(Value::as_object_mut)
            .collect()
    }
}

/// The keys `MetadataAsDictionary.Clear` keeps: the ones a document can't be saved
/// correctly without. `Raven-Rust-Type` is this client's `Raven-Clr-Type` (ADR-0004).
fn is_kept_by_clear(key: &str) -> bool {
    matches!(
        key,
        keys::COLLECTION
            | keys::ID
            | keys::CHANGE_VECTOR
            | keys::LAST_MODIFIED
            | keys::RAVEN_CLR_TYPE
            | keys::RAVEN_RUST_TYPE
    )
}

/// The `@metadata` of a tracked document, from
/// [`metadata_for`](super::AdvancedSessionOperations::metadata_for) (C#'s
/// `MetadataAsDictionary` behind `GetMetadataFor`).
///
/// It dereferences to the JSON object, so it has the methods of
/// `serde_json::Map<String, Value>` (`get`, `contains_key`, `keys`, `iter`, `len`, …) next
/// to the typed getters of [`MetadataExt`]. Keys starting with `@` belong to the server
/// (`@id`, `@change-vector`, `@last-modified`, …); custom keys are kept with the document.
///
/// # Changes
///
/// What you change here is saved by the next `save_changes`, even if the entity itself
/// didn't change, and shows up in `has_changes` and `what_changed` (as `@metadata.<key>`).
/// That includes nested objects: reach them through
/// [`get_object_mut`](Self::get_object_mut) or [`get_objects_mut`](Self::get_objects_mut).
///
/// The session decides by comparing the metadata with the document as loaded or last
/// saved, as it does for the entity: setting a key to the value it already has changes
/// nothing, and nothing is sent.
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # use serde_json::json;
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String> }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.load::<User>("users/1").await?.expect("exists");
/// let mut metadata = session.advanced().metadata_for(&user)?;
/// metadata.insert("Reviewed".to_owned(), true.into());
/// metadata.insert("Review".to_owned(), json!({ "By": "ayende", "Stars": 4 }));
/// if let Some(review) = metadata.get_object_mut("Review") {
///     review.insert("Stars".to_owned(), 5.into());
/// }
/// session.save_changes().await?;
/// # Ok(()) }
/// ```
///
/// The dictionary borrows the session, so it can't be kept across `save_changes`; ask for
/// it again afterwards. (In C# a dictionary obtained before `SaveChanges` is silently
/// disconnected by it.)
///
/// ```compile_fail,E0499
/// # use ravendb_client::{Doc, Document, DocumentSession};
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String> }
/// # async fn demo(mut session: DocumentSession, user: Doc<User>) -> ravendb_client::Result<()> {
/// let mut metadata = session.advanced().metadata_for(&user)?;
/// session.save_changes().await?;
/// metadata.insert("Reviewed".to_owned(), true.into()); // the session is still borrowed
/// # Ok(()) }
/// ```
pub struct MetadataDictionary<'a> {
    metadata: &'a mut Map<String, Value>,
    changed: &'a mut bool,
}

impl<'a> MetadataDictionary<'a> {
    pub(crate) fn new(metadata: &'a mut Map<String, Value>, changed: &'a mut bool) -> Self {
        Self { metadata, changed }
    }

    /// A string value (C#'s `GetString`). `None` when the key is missing or isn't a string.
    pub fn get_string(&self, key: &str) -> Option<&str> {
        self.metadata.get_string(key)
    }

    /// A boolean value (C#'s `GetBoolean`).
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.metadata.get_bool(key)
    }

    /// An integer value (C#'s `GetLong`).
    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.metadata.get_i64(key)
    }

    /// A number as a float (C#'s `GetDouble`); integers convert.
    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.metadata.get_f64(key)
    }

    /// A nested object (C#'s `GetObject`). It has the typed getters of [`MetadataExt`].
    pub fn get_object(&self, key: &str) -> Option<&Map<String, Value>> {
        self.metadata.get_object(key)
    }

    /// A nested object, to change it (C#'s `GetObject`, whose result is a dictionary that
    /// marks its parents changed). Getting it counts as a change of the metadata; whether
    /// anything is saved is still decided by comparing values.
    pub fn get_object_mut(&mut self, key: &str) -> Option<&mut Map<String, Value>> {
        let object = self.metadata.get_object_mut(key)?;
        *self.changed = true;
        Some(object)
    }

    /// An array of any values, such as the names in `@counters`.
    pub fn get_array(&self, key: &str) -> Option<&Vec<Value>> {
        self.metadata.get_array(key)
    }

    /// An array of objects (C#'s `GetObjects`), such as `@attachments`. `None` when the
    /// value isn't an array or one of its elements isn't an object.
    pub fn get_objects(&self, key: &str) -> Option<Vec<&Map<String, Value>>> {
        self.metadata.get_objects(key)
    }

    /// An array of objects, to change them. Getting them counts as a change of the
    /// metadata; whether anything is saved is still decided by comparing values.
    pub fn get_objects_mut(&mut self, key: &str) -> Option<Vec<&mut Map<String, Value>>> {
        let objects = self.metadata.get_objects_mut(key)?;
        *self.changed = true;
        Some(objects)
    }

    /// Sets a key (C#'s indexer setter) and returns the value it had. Setting the value the
    /// key already has isn't a change.
    pub fn insert(&mut self, key: String, value: Value) -> Option<Value> {
        if self.metadata.get(&key) != Some(&value) {
            *self.changed = true;
        }
        self.metadata.insert(key, value)
    }

    /// Removes a key (C#'s `Remove`) and returns its value. Removing a key that isn't there
    /// isn't a change.
    pub fn remove(&mut self, key: &str) -> Option<Value> {
        let removed = self.metadata.remove(key);
        if removed.is_some() {
            *self.changed = true;
        }
        removed
    }

    /// Port of `Clear`: removes every key except the ones the document needs to be saved
    /// as what it is: `@collection`, `@id`, `@change-vector`, `@last-modified` and the type
    /// (`Raven-Rust-Type`, `Raven-Clr-Type`).
    pub fn clear(&mut self) {
        let before = self.metadata.len();
        self.metadata.retain(|key, _| is_kept_by_clear(key));
        if self.metadata.len() != before {
            *self.changed = true;
        }
    }

    /// Whether the metadata was changed through a dictionary since the document was loaded
    /// or last saved (C#'s `Changed`).
    ///
    /// [`insert`](Self::insert), [`remove`](Self::remove) and [`clear`](Self::clear) look
    /// at what they do, as C# does. Every other mutable access
    /// ([`get_object_mut`](Self::get_object_mut), [`get_objects_mut`](Self::get_objects_mut)
    /// and the map's own methods such as `get_mut`, `entry` or `retain`) counts as a change
    /// without looking. So this is never `false` after a change, but it can be `true` when
    /// the values are what they were: `save_changes`, `has_changed` and `what_changed`
    /// compare the values and are exact.
    pub fn is_changed(&self) -> bool {
        *self.changed
    }
}

impl Deref for MetadataDictionary<'_> {
    type Target = Map<String, Value>;

    fn deref(&self) -> &Self::Target {
        self.metadata
    }
}

impl DerefMut for MetadataDictionary<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        *self.changed = true;
        self.metadata
    }
}

impl<'d> IntoIterator for &'d MetadataDictionary<'_> {
    type Item = (&'d String, &'d Value);
    type IntoIter = serde_json::map::Iter<'d>;

    fn into_iter(self) -> Self::IntoIter {
        self.metadata.iter()
    }
}

impl<'d> IntoIterator for &'d mut MetadataDictionary<'_> {
    type Item = (&'d String, &'d mut Value);
    type IntoIter = serde_json::map::IterMut<'d>;

    fn into_iter(self) -> Self::IntoIter {
        *self.changed = true;
        self.metadata.iter_mut()
    }
}

impl fmt::Debug for MetadataDictionary<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.metadata, f)
    }
}

#[cfg(test)]
mod tests {
    //! The dirty-flag cases are ported from the Node.js client's
    //! test/Documents/MetadataAsDictTests.ts and the Python client's
    //! ravendb/tests/documents_tests/test_metadata_as_dictionary.py (both MIT). Those
    //! clients keep a nested change in the nested dictionary; C# marks the parents, which
    //! is what the session needs and what is tested here.

    use super::*;
    use serde_json::json;

    fn source() -> Map<String, Value> {
        let Value::Object(map) = json!({
            "Raven-Rust-Type": "User",
            "@collection": "Users",
            "@nested-object-types": {
                "people[]": "User",
                "SignedUpAt": "date"
            }
        }) else {
            unreachable!()
        };
        map
    }

    #[test]
    fn writes_mark_the_metadata_changed() {
        let Value::Object(mut map) =
            json!({ "s": "x", "b": true, "i": 3, "f": 1.5, "o": {}, "a": [] })
        else {
            unreachable!()
        };
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        assert_eq!(metadata.get_string("s"), Some("x"));
        assert_eq!(metadata.get_bool("b"), Some(true));
        assert_eq!(metadata.get_i64("i"), Some(3));
        assert_eq!(metadata.get_f64("f"), Some(1.5));
        assert!(metadata.get_object("o").is_some());
        assert!(metadata.get_array("a").is_some());
        assert_eq!(metadata.len(), 6);
        assert!(!metadata.is_changed());
        metadata.insert("k".into(), json!(1));
        assert!(metadata.is_changed());
        assert!(format!("{metadata:?}").contains("\"k\""));
        assert!(changed);
    }

    #[test]
    fn it_looks_like_the_source_object() {
        let mut map = source();
        let mut changed = false;
        let metadata = MetadataDictionary::new(&mut map, &mut changed);
        assert_eq!(Value::Object(metadata.clone()), Value::Object(source()));
        assert_eq!(metadata.len(), 3);
        assert_eq!(metadata.get_string("Raven-Rust-Type"), Some("User"));
        assert_eq!(metadata.get_string("@collection"), Some("Users"));
        assert_eq!(metadata["@collection"], json!("Users"));
        assert!(metadata.contains_key("@nested-object-types"));
        assert_eq!(
            metadata.keys().collect::<Vec<_>>(),
            source().keys().collect::<Vec<_>>()
        );
        let mut seen = 0;
        for (key, value) in &metadata {
            assert_eq!(source().get(key), Some(value));
            seen += 1;
        }
        assert_eq!(seen, 3);
        assert!(!metadata.is_changed(), "reading isn't a change");
    }

    #[test]
    fn nested_objects_have_the_typed_getters() {
        let mut map = source();
        let mut changed = false;
        let metadata = MetadataDictionary::new(&mut map, &mut changed);
        let nested = metadata.get_object("@nested-object-types").expect("object");
        assert_eq!(nested.get_string("people[]"), Some("User"));
        assert_eq!(nested.get_string("SignedUpAt"), Some("date"));
        assert_eq!(nested.len(), 2);
        assert!(metadata.get_object("@collection").is_none(), "a string");
        assert!(metadata.get_object("Missing").is_none());
        assert!(!metadata.is_changed());
    }

    #[test]
    fn setting_a_key_updates_the_dirty_flag() {
        let mut map = source();
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        assert!(!metadata.is_changed());
        let old = metadata.insert("@collection".into(), json!("Magic"));
        assert_eq!(old, Some(json!("Users")));
        assert_eq!(metadata.get_string("@collection"), Some("Magic"));
        assert!(metadata.is_changed());
    }

    #[test]
    fn a_nested_change_marks_the_metadata_changed() {
        let mut map = source();
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        assert!(
            metadata.get_object_mut("Missing").is_none() && !metadata.is_changed(),
            "nothing was handed out"
        );
        assert!(
            metadata.get_object_mut("@collection").is_none() && !metadata.is_changed(),
            "not an object"
        );
        let nested = metadata
            .get_object_mut("@nested-object-types")
            .expect("object");
        nested.insert("SignedUpAt".into(), json!("newtype"));
        assert_eq!(
            metadata
                .get_object("@nested-object-types")
                .and_then(|nested| nested.get_string("SignedUpAt")),
            Some("newtype")
        );
        assert!(metadata.is_changed());
        assert!(changed);
        assert_eq!(
            map["@nested-object-types"],
            json!({ "people[]": "User", "SignedUpAt": "newtype" }),
            "the change is in the tracked metadata itself"
        );
    }

    #[test]
    fn the_dirty_flag_stays_when_nothing_changes() {
        let mut map = source();
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        metadata.insert("@collection".into(), json!("Users"));
        assert_eq!(metadata.remove("@refresh"), None);
        let nested = json!({ "people[]": "User", "SignedUpAt": "date" });
        metadata.insert("@nested-object-types".into(), nested);
        assert!(!metadata.is_changed());
        assert_eq!(Value::Object(map), Value::Object(source()));
    }

    #[test]
    fn a_new_key_and_a_removed_key_update_the_dirty_flag() {
        let mut map = source();
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        metadata.insert("@refresh".into(), json!("2030-01-01T00:00:00.0000000Z"));
        assert!(metadata.is_changed());

        let mut other = source();
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut other, &mut changed);
        assert_eq!(metadata.remove("@collection"), Some(json!("Users")));
        assert!(metadata.is_changed());
        assert!(!metadata.contains_key("@collection"));

        let mut other = source();
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut other, &mut changed);
        metadata.insert("@collection".into(), Value::Null);
        assert!(metadata.is_changed(), "null isn't the value it had");
    }

    #[test]
    fn clear_keeps_what_the_document_needs() {
        let Value::Object(mut map) = json!({
            "@collection": "Users",
            "@id": "users/1",
            "@change-vector": "A:1",
            "@last-modified": "2026-01-01T00:00:00.0000000Z",
            "Raven-Rust-Type": "User",
            "Raven-Clr-Type": "App.User, App",
            "@flags": "HasAttachments",
            "Custom": { "Nested": true }
        }) else {
            unreachable!()
        };
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        metadata.clear();
        assert!(metadata.is_changed());
        let mut keys: Vec<&str> = metadata.keys().map(String::as_str).collect();
        keys.sort_unstable();
        assert_eq!(
            keys,
            [
                "@change-vector",
                "@collection",
                "@id",
                "@last-modified",
                "Raven-Clr-Type",
                "Raven-Rust-Type"
            ]
        );

        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        metadata.clear();
        assert!(!metadata.is_changed(), "nothing was left to remove");
    }

    #[test]
    fn arrays_of_objects_are_read_and_changed_in_place() {
        let Value::Object(mut map) = json!({
            "@attachments": [
                { "Name": "a.png", "Size": 3, "ContentType": "image/png" },
                { "Name": "b.txt", "Size": 5, "ContentType": "text/plain" }
            ],
            "@counters": ["Likes", "Views"],
            "Mixed": [{ "A": 1 }, 2]
        }) else {
            unreachable!()
        };
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        let attachments = metadata.get_objects("@attachments").expect("objects");
        assert_eq!(attachments.len(), 2);
        assert_eq!(attachments[0].get_string("Name"), Some("a.png"));
        assert_eq!(attachments[1].get_i64("Size"), Some(5));
        assert_eq!(metadata.get_array("@counters").map(Vec::len), Some(2));
        assert!(metadata.get_objects("@counters").is_none(), "strings");
        assert!(metadata.get_objects("Mixed").is_none(), "not all objects");
        assert!(metadata.get_objects("Missing").is_none());
        assert!(metadata.get_objects_mut("Mixed").is_none());
        assert!(metadata.get_objects_mut("Missing").is_none());
        assert!(!metadata.is_changed());

        let mut attachments = metadata.get_objects_mut("@attachments").expect("objects");
        attachments[1].insert("Size".into(), json!(6));
        assert!(metadata.is_changed());
        // C# replaces the array with the changed element here; the element changes in place.
        assert_eq!(
            map["@attachments"],
            json!([
                { "Name": "a.png", "Size": 3, "ContentType": "image/png" },
                { "Name": "b.txt", "Size": 6, "ContentType": "text/plain" }
            ])
        );
    }

    #[test]
    fn any_other_mutable_access_counts_as_a_change() {
        let mut map = source();
        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        assert!(metadata.get_mut("@collection").is_some());
        assert!(metadata.is_changed());

        let mut changed = false;
        let mut metadata = MetadataDictionary::new(&mut map, &mut changed);
        for (_, value) in &mut metadata {
            if value.is_string() {
                *value = json!("x");
            }
        }
        assert!(metadata.is_changed());
        assert_eq!(metadata.get_string("@collection"), Some("x"));
    }

    #[test]
    fn plain_maps_have_the_typed_getters() {
        let Value::Object(mut map) = json!({
            "s": "x", "b": false, "i": 0, "big": 47_546_921_371_i64, "f": 1.5, "whole": 2.0,
            "n": null,
            "o": { "deep": { "deeper": { "s": "y" } } },
            "a": [{ "k": 1 }, { "k": 2 }]
        }) else {
            unreachable!()
        };
        assert_eq!(map.get_string("s"), Some("x"));
        assert_eq!(map.get_string("i"), None, "no conversion between types");
        assert_eq!(map.get_string("n"), None);
        assert_eq!(map.get_bool("b"), Some(false));
        assert_eq!(map.get_i64("i"), Some(0));
        assert_eq!(map.get_i64("big"), Some(47_546_921_371));
        assert_eq!(map.get_i64("f"), None);
        assert_eq!(map.get_i64("whole"), None);
        assert_eq!(map.get_f64("f"), Some(1.5));
        assert_eq!(map.get_f64("i"), Some(0.0));
        assert_eq!(map.get_f64("s"), None);
        assert_eq!(
            map.get_object("o")
                .and_then(|o| o.get_object("deep"))
                .and_then(|o| o.get_object("deeper"))
                .and_then(|o| o.get_string("s")),
            Some("y")
        );
        assert_eq!(
            map.get_objects("a")
                .expect("objects")
                .iter()
                .filter_map(|o| o.get_i64("k"))
                .collect::<Vec<_>>(),
            [1, 2]
        );
        assert_eq!(map.get_array("a").map(Vec::len), Some(2));
        assert!(map.get_array("o").is_none());

        map.get_object_mut("o")
            .and_then(|o| o.get_object_mut("deep"))
            .and_then(|o| o.get_object_mut("deeper"))
            .expect("objects")
            .insert("s".into(), json!("z"));
        for object in map.get_objects_mut("a").expect("objects") {
            object.remove("k");
        }
        assert_eq!(map["o"], json!({ "deep": { "deeper": { "s": "z" } } }));
        assert_eq!(map["a"], json!([{}, {}]));
        assert!(map.get_object_mut("s").is_none());
        assert!(map.get_objects_mut("o").is_none());
    }
}
