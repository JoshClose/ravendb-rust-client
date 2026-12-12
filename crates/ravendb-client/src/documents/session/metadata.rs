//! Port of `IMetadataDictionary` (`Raven.Client/Documents/Session/IMetadataDictionary.cs`)
//! and `MetadataAsDictionary` (`Raven.Client/Json/MetadataAsDictionary.cs`) for the session's
//! `metadata_for`.

use serde_json::{Map, Value};
use std::fmt;
use std::ops::{Deref, DerefMut};

/// The `@metadata` of a tracked document, from
/// [`metadata_for`](super::AdvancedSessionOperations::metadata_for).
///
/// It dereferences to the JSON object. Changing it (through `DerefMut`) marks the document
/// changed, so the next `save_changes` writes the new metadata even if the entity itself
/// didn't change. Keys starting with `@` belong to the server (`@id`, `@change-vector`,
/// `@last-modified`, …); custom keys are kept with the document.
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String> }
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session.load::<User>("users/1").await?.expect("exists");
/// let mut metadata = session.advanced().metadata_for(&user)?;
/// metadata.insert("Reviewed".to_owned(), true.into());
/// session.save_changes().await?;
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

    /// A string value (C#'s `GetString`).
    pub fn get_string(&self, key: &str) -> Option<&str> {
        self.metadata.get(key).and_then(Value::as_str)
    }

    /// A boolean value (C#'s `GetBoolean`).
    pub fn get_bool(&self, key: &str) -> Option<bool> {
        self.metadata.get(key).and_then(Value::as_bool)
    }

    /// An integer value (C#'s `GetLong`).
    pub fn get_i64(&self, key: &str) -> Option<i64> {
        self.metadata.get(key).and_then(Value::as_i64)
    }

    /// A floating-point value (C#'s `GetDouble`).
    pub fn get_f64(&self, key: &str) -> Option<f64> {
        self.metadata.get(key).and_then(Value::as_f64)
    }

    /// A nested object (C#'s `GetObject`).
    pub fn get_object(&self, key: &str) -> Option<&Map<String, Value>> {
        self.metadata.get(key).and_then(Value::as_object)
    }

    /// An array (C#'s `GetObjects`).
    pub fn get_array(&self, key: &str) -> Option<&Vec<Value>> {
        self.metadata.get(key).and_then(Value::as_array)
    }

    /// Whether the metadata was changed through this dictionary since the last save.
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

impl fmt::Debug for MetadataDictionary<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Debug::fmt(&*self.metadata, f)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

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
}
