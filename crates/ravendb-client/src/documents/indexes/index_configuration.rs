//! Port of `Raven.Client/Documents/Indexes/IndexConfiguration.cs`.

use indexmap::IndexMap;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::ops::{Deref, DerefMut};

/// Port of `IndexConfiguration`: per-index overrides of the server's `Indexing.*`
/// configuration (`Indexing.MapBatchSize`, `Indexing.Static.SearchEngineType`, …).
///
/// A map from setting names to values, in insertion order. Reading accepts values of any
/// JSON type and keeps them as text, as C#'s `FillFromBlittableJson` does.
///
/// ```
/// use ravendb_client::documents::indexes::IndexConfiguration;
///
/// let mut configuration = IndexConfiguration::new();
/// configuration.insert("Indexing.MapBatchSize".into(), "128".into());
/// assert_eq!(configuration.value("Indexing.MapBatchSize"), Some("128"));
/// assert_eq!(configuration.value("Missing"), None);
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(transparent)]
pub struct IndexConfiguration(IndexMap<String, String>);

impl IndexConfiguration {
    /// An empty configuration.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `GetValue`: the value of `key`, if set.
    pub fn value(&self, key: &str) -> Option<&str> {
        self.0.get(key).map(String::as_str)
    }
}

impl Deref for IndexConfiguration {
    type Target = IndexMap<String, String>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for IndexConfiguration {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl<K: Into<String>, V: Into<String>> FromIterator<(K, V)> for IndexConfiguration {
    fn from_iter<I: IntoIterator<Item = (K, V)>>(iter: I) -> Self {
        Self(
            iter.into_iter()
                .map(|(k, v)| (k.into(), v.into()))
                .collect(),
        )
    }
}

impl<K: Into<String>, V: Into<String>, const N: usize> From<[(K, V); N]> for IndexConfiguration {
    fn from(values: [(K, V); N]) -> Self {
        values.into_iter().collect()
    }
}

impl<'de> Deserialize<'de> for IndexConfiguration {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = Option::<IndexMap<String, Value>>::deserialize(deserializer)?;
        Ok(Self(
            values
                .unwrap_or_default()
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
        let configuration: IndexConfiguration =
            serde_json::from_str(r#"{"A":"1","B":2,"C":true,"D":null}"#).unwrap();
        assert_eq!(configuration.value("A"), Some("1"));
        assert_eq!(configuration.value("B"), Some("2"));
        assert_eq!(configuration.value("C"), Some("true"));
        assert_eq!(configuration.value("D"), None);
        assert_eq!(
            serde_json::to_string(&configuration).unwrap(),
            r#"{"A":"1","B":"2","C":"true"}"#
        );
    }

    #[test]
    fn compares_contents() {
        let a = IndexConfiguration::from([("A", "1"), ("B", "2")]);
        let b = IndexConfiguration::from([("B", "2"), ("A", "1")]);
        assert_eq!(a, b);
    }
}
