//! Port of `Raven.Client/Documents/Indexes/IndexSchemaDefinitions.cs` (7.2).

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::ops::{Deref, DerefMut};

/// Port of `IndexSchemaDefinitions`: JSON schemas by collection name, which an index map
/// checks documents against with `Schema.GetErrorsFor(doc)` (`schema.getErrorsFor(doc)` in
/// JavaScript).
///
/// A map from collection names to schema text, in insertion order; equality ignores the
/// order, as C#'s `ContentEquals` does. Reading accepts values of any JSON type and keeps
/// them as text, as C#'s `FillFromBlittableJson` does.
///
/// ```
/// use ravendb_client::documents::indexes::IndexSchemaDefinitions;
///
/// let schemas = IndexSchemaDefinitions::from([(
///     "Users",
///     r#"{"properties":{"Name":{"maxLength":10}}}"#,
/// )]);
/// assert_eq!(schemas.value("Users"), Some(r#"{"properties":{"Name":{"maxLength":10}}}"#));
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct IndexSchemaDefinitions(IndexMap<String, String>);

impl IndexSchemaDefinitions {
    /// No schemas.
    pub fn new() -> Self {
        Self::default()
    }

    /// The schema of `collection`, if set.
    pub fn value(&self, collection: &str) -> Option<&str> {
        self.0.get(collection).map(String::as_str)
    }
}

impl Deref for IndexSchemaDefinitions {
    type Target = IndexMap<String, String>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for IndexSchemaDefinitions {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<K: Into<String>, V: Into<String>> FromIterator<(K, V)> for IndexSchemaDefinitions {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(
            iter.into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }
}

impl<K: Into<String>, V: Into<String>, const N: usize> From<[(K, V); N]>
    for IndexSchemaDefinitions
{
    fn from(values: [(K, V); N]) -> Self {
        values.into_iter().collect()
    }
}

impl<'de> Deserialize<'de> for IndexSchemaDefinitions {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = IndexMap::<String, Value>::deserialize(deserializer)?;
        Ok(Self(
            values
                .into_iter()
                .filter_map(|(key, value)| match value {
                    Value::Null => None,
                    Value::String(value) => Some((key, value)),
                    value => Some((key, value.to_string())),
                })
                .collect(),
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_values_of_any_type_as_text() {
        let schemas: IndexSchemaDefinitions =
            serde_json::from_str(r#"{"Users":"{}","Orders":{"required":["Name"]},"X":null}"#)
                .unwrap();
        assert_eq!(schemas.value("Users"), Some("{}"));
        assert_eq!(schemas.value("Orders"), Some(r#"{"required":["Name"]}"#));
        assert_eq!(schemas.value("X"), None);
        assert_eq!(
            serde_json::to_string(&schemas).unwrap(),
            r#"{"Users":"{}","Orders":"{\"required\":[\"Name\"]}"}"#
        );
    }

    #[test]
    fn compares_contents() {
        let a = IndexSchemaDefinitions::from([("A", "1"), ("B", "2")]);
        let b = IndexSchemaDefinitions::from([("B", "2"), ("A", "1")]);
        assert_eq!(a, b);
        assert_ne!(a, IndexSchemaDefinitions::from([("A", "1")]));
    }
}
