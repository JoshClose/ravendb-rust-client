//! Port of `Raven.Client/Documents/Operations/PatchRequest.cs`.

use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::Value;

/// A JavaScript patch: the script and the arguments it reads from `args`.
///
/// ```
/// use ravendb_client::documents::operations::PatchRequest;
///
/// let patch = PatchRequest::new("this.Name = args.name;").with_value("name", "Jane");
/// assert_eq!(
///     serde_json::to_string(&patch).unwrap(),
///     r#"{"Script":"this.Name = args.name;","Values":{"name":"Jane"}}"#
/// );
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct PatchRequest {
    /// Port of `Script`.
    pub script: String,
    values: Vec<(String, Value)>,
}

impl PatchRequest {
    /// A patch running `script`, with no arguments.
    pub fn new(script: impl Into<String>) -> Self {
        Self {
            script: script.into(),
            values: Vec::new(),
        }
    }

    /// Sets the argument `name` (C#'s `Values[name] = value`). Arguments are written in the
    /// order they were first set.
    pub fn with_value(mut self, name: impl Into<String>, value: impl Into<Value>) -> Self {
        self.set_value(name, value);
        self
    }

    /// Sets the argument `name`, replacing an earlier value.
    pub fn set_value(&mut self, name: impl Into<String>, value: impl Into<Value>) {
        let name = name.into();
        let value = value.into();
        match self.values.iter_mut().find(|(n, _)| *n == name) {
            Some((_, existing)) => *existing = value,
            None => self.values.push((name, value)),
        }
    }

    /// Port of `Values`: the arguments, in the order they were set.
    pub fn values(&self) -> impl Iterator<Item = (&str, &Value)> {
        self.values.iter().map(|(n, v)| (n.as_str(), v))
    }
}

/// The arguments as a JSON object in insertion order.
struct Values<'a>(&'a [(String, Value)]);

impl Serialize for Values<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

/// Port of `PatchRequest.ToJson`: `{"Script":…,"Values":{…}}`.
impl Serialize for PatchRequest {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(2))?;
        map.serialize_entry("Script", &self.script)?;
        map.serialize_entry("Values", &Values(&self.values))?;
        map.end()
    }
}

impl<'de> Deserialize<'de> for PatchRequest {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Raw {
            #[serde(default)]
            script: Option<String>,
            #[serde(default)]
            values: Option<serde_json::Map<String, Value>>,
        }
        let raw = Raw::deserialize(deserializer)?;
        Ok(Self {
            script: raw.script.unwrap_or_default(),
            values: raw.values.unwrap_or_default().into_iter().collect(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn writes_values_in_insertion_order() {
        let mut patch = PatchRequest::new("this.Name = args.name;")
            .with_value("name", "Jane")
            .with_value("tags", json!(["a", "b"]))
            .with_value("n", 5)
            .with_value("d", 1.5)
            .with_value("nothing", Value::Null);
        patch.set_value("name", "Joan");
        assert_eq!(
            serde_json::to_string(&patch).unwrap(),
            r#"{"Script":"this.Name = args.name;","Values":{"name":"Joan","tags":["a","b"],"n":5,"d":1.5,"nothing":null}}"#
        );
        assert_eq!(
            serde_json::to_string(&PatchRequest::new("this.X = 1")).unwrap(),
            r#"{"Script":"this.X = 1","Values":{}}"#
        );
        let parsed: PatchRequest =
            serde_json::from_str(r#"{"Script":"x","Values":{"a":1}}"#).unwrap();
        assert_eq!(parsed.values().count(), 1);
    }
}
