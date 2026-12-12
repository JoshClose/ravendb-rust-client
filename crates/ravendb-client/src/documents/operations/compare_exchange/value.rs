//! Port of `Raven.Client/Documents/Operations/CompareExchange/CompareExchangeValue.cs`,
//! `CompareExchangeResult.cs` and `CompareExchangeValueResultParser.cs`.

use crate::constants;
use crate::exceptions::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The field that holds the value in a stored compare exchange entry (C#'s
/// `Constants.CompareExchange.ObjectFieldName`).
pub(crate) const OBJECT_FIELD_NAME: &str = "Object";

/// A compare exchange entry: a cluster-wide key with a value and the index used for
/// concurrency checks.
///
/// Port of `CompareExchangeValue<T>`. `value` is `None` when the entry holds no value: C#
/// gives `default(T)` there (a missing key in [`GetCompareExchangeValuesOperation`] results,
/// or a stored `null`).
///
/// [`GetCompareExchangeValuesOperation`]: super::GetCompareExchangeValuesOperation
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CompareExchangeValue<T> {
    /// Port of `Key`.
    pub key: String,
    /// Port of `Index`: the entry's current index, used for concurrency checks.
    pub index: i64,
    /// Port of `Value`.
    pub value: Option<T>,
    /// Port of `ChangeVector`.
    pub change_vector: Option<String>,
    /// Port of `Metadata` (`@metadata` of the stored value), when it has any.
    pub metadata: Option<Map<String, Value>>,
}

impl<T> CompareExchangeValue<T> {
    /// Port of `CompareExchangeValue(key, index, value)`.
    pub fn new(key: impl Into<String>, index: i64, value: T) -> Self {
        Self {
            key: key.into(),
            index,
            value: Some(value),
            change_vector: None,
            metadata: None,
        }
    }

    /// Port of the `metadata` parameter of the constructor.
    pub fn with_metadata(mut self, metadata: Map<String, Value>) -> Self {
        self.metadata = Some(metadata);
        self
    }
}

/// The outcome of putting or deleting a compare exchange value.
///
/// Port of `CompareExchangeResult<T>`. When the operation fails its concurrency check
/// (`successful` is `false`), `value` and `index` are the entry's current ones.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct CompareExchangeResult<T> {
    /// Port of `Value`: `None` when the entry has no value (C#'s `default(T)`).
    pub value: Option<T>,
    /// Port of `Index`.
    pub index: i64,
    /// Port of `Successful`.
    pub successful: bool,
}

impl<T: DeserializeOwned> CompareExchangeResult<T> {
    /// Port of `ParseFromBlittable`.
    pub(crate) fn parse(response: Option<&[u8]>) -> Result<Self> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        let response: Map<String, Value> = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the compare exchange result", e))?;
        let Some(index) = response.get("Index").and_then(Value::as_i64) else {
            return Err(invalid_data("Response is invalid. Index is missing."));
        };
        let successful = response
            .get("Successful")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let value = deserialize_object(response.get("Value").unwrap_or(&Value::Null))?;
        Ok(Self {
            value,
            index,
            successful,
        })
    }
}

fn invalid_data(message: &str) -> Error {
    Error::InvalidData {
        message: message.to_owned(),
        source: None,
    }
}

/// Port of `CompareExchangeValueResultParser<T>.GetValues`: the `Results` of a
/// `GET /cmpxchg` response by key. A 404 (`None`) gives no values.
///
/// C# keys the dictionary case-insensitively; the keys here are the ones the server sent.
pub(crate) fn get_values<T: DeserializeOwned>(
    response: Option<&[u8]>,
) -> Result<HashMap<String, CompareExchangeValue<T>>> {
    let mut results = HashMap::new();
    for value in parse_items(response)? {
        results.insert(value.key.clone(), value);
    }
    Ok(results)
}

/// Port of `CompareExchangeValueResultParser<T>.GetValue`: the first of the `Results`.
pub(crate) fn get_value<T: DeserializeOwned>(
    response: Option<&[u8]>,
) -> Result<Option<CompareExchangeValue<T>>> {
    Ok(parse_items(response)?.into_iter().next())
}

fn parse_items<T: DeserializeOwned>(
    response: Option<&[u8]>,
) -> Result<Vec<CompareExchangeValue<T>>> {
    let Some(response) = response else {
        return Ok(Vec::new()); // 404
    };
    let mut response: Map<String, Value> = serde_json::from_slice(response)
        .map_err(|e| Error::deserialization("the compare exchange values", e))?;
    let Some(Value::Array(items)) = response.remove("Results") else {
        return Err(invalid_data("Response is invalid. Results is missing."));
    };
    items
        .iter()
        .map(|item| {
            get_single_value(item)?
                .ok_or_else(|| invalid_data("Response is invalid. Item is null."))
        })
        .collect()
}

/// Port of `CompareExchangeValueResultParser<T>.GetSingleValue`: one
/// `{"Key":…,"Index":…,"Value":{…},"ChangeVector":…}` item. `null` gives `None`.
pub(crate) fn get_single_value<T: DeserializeOwned>(
    item: &Value,
) -> Result<Option<CompareExchangeValue<T>>> {
    let item = match item {
        Value::Null => return Ok(None),
        Value::Object(item) => item,
        _ => return Err(Error::invalid_response()),
    };
    let Some(key) = item.get("Key").and_then(Value::as_str) else {
        return Err(invalid_data("Response is invalid. Key is missing."));
    };
    let Some(index) = item.get("Index").and_then(Value::as_i64) else {
        return Err(invalid_data("Response is invalid. Index is missing."));
    };
    let Some(raw) = item.get("Value") else {
        return Err(invalid_data("Response is invalid. Value is missing."));
    };
    let change_vector = item
        .get("ChangeVector")
        .and_then(Value::as_str)
        .map(str::to_owned);

    let metadata = match raw.get(constants::documents::metadata::KEY) {
        Some(Value::Object(metadata)) => Some(metadata.clone()),
        _ => None,
    };
    Ok(Some(CompareExchangeValue {
        key: key.to_owned(),
        index,
        value: deserialize_object(raw)?,
        change_vector,
        metadata,
    }))
}

/// Port of `CompareExchangeValueResultParser<T>.DeserializeObject`: the stored
/// `{"Object":…}` wrapper gives its `Object`; a value stored without the wrapper is read as
/// a whole. `null` (or a `null` `Object`) gives `None`, C#'s `default(T)`.
pub(crate) fn deserialize_object<T: DeserializeOwned>(raw: &Value) -> Result<Option<T>> {
    let value = match raw {
        Value::Null => return Ok(None),
        Value::Object(map) => match map.get(OBJECT_FIELD_NAME) {
            Some(Value::Null) => return Ok(None),
            Some(value) => value,
            None => raw,
        },
        other => other,
    };
    T::deserialize(value)
        .map(Some)
        .map_err(|e| Error::deserialization("the compare exchange value", e))
}

/// Port of `ClusterTransactionOperationsBase.CompareExchangeSessionValue.ValidateMetadataForPut`.
pub(crate) fn validate_metadata_for_put(key: &str, metadata: &Map<String, Value>) -> Result<()> {
    let expires = constants::documents::metadata::EXPIRES;
    match metadata.get(expires) {
        None | Some(Value::String(_)) => Ok(()),
        Some(Value::Null) => Err(Error::invalid_argument(format!(
            "The value of {expires} metadata for compare exchange '{key}' is null."
        ))),
        Some(_) => Err(Error::invalid_argument(format!(
            "The type of {expires} metadata for compare exchange '{key}' is not valid. Use the following type: DateTime or String"
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use serde_json::json;

    #[derive(Debug, Deserialize, PartialEq)]
    #[serde(rename_all = "PascalCase")]
    struct User {
        name: String,
    }

    #[test]
    fn parses_values_like_csharp() {
        let response = json!({"Results": [
            {"Key": "users/1", "Index": 5, "ChangeVector": "A:1", "Value": {"Object": {"Name": "John"}, "@metadata": {"Custom": "x"}}},
            {"Key": "users/2", "Index": -1, "Value": null},
        ]})
        .to_string();
        let values = get_values::<User>(Some(response.as_bytes())).unwrap();
        assert_eq!(values.len(), 2);
        let first = &values["users/1"];
        assert_eq!(first.index, 5);
        assert_eq!(first.change_vector.as_deref(), Some("A:1"));
        assert_eq!(first.value.as_ref().unwrap().name, "John");
        assert_eq!(first.metadata.as_ref().unwrap()["Custom"], "x");
        let missing = &values["users/2"];
        assert_eq!(missing.index, -1);
        assert!(missing.value.is_none() && missing.metadata.is_none());

        assert!(get_values::<User>(None).unwrap().is_empty());
        assert!(get_value::<User>(None).unwrap().is_none());
        assert!(
            get_value::<User>(Some(br#"{"Results":[]}"#))
                .unwrap()
                .is_none()
        );
        let one = get_value::<String>(Some(
            br#"{"Results":[{"Key":"k","Index":1,"Value":{"Object":"v"}}]}"#,
        ))
        .unwrap()
        .unwrap();
        assert_eq!(one.value.as_deref(), Some("v"));
    }

    #[test]
    fn reports_invalid_responses_like_csharp() {
        let message = |response: &[u8]| match get_values::<Value>(Some(response)) {
            Err(Error::InvalidData { message, .. }) => message,
            other => panic!("{other:?}"),
        };
        assert_eq!(message(b"{}"), "Response is invalid. Results is missing.");
        assert_eq!(
            message(br#"{"Results":[null]}"#),
            "Response is invalid. Item is null."
        );
        assert_eq!(
            message(br#"{"Results":[{"Index":1,"Value":null}]}"#),
            "Response is invalid. Key is missing."
        );
        assert_eq!(
            message(br#"{"Results":[{"Key":"a","Value":null}]}"#),
            "Response is invalid. Index is missing."
        );
        assert_eq!(
            message(br#"{"Results":[{"Key":"a","Index":1}]}"#),
            "Response is invalid. Value is missing."
        );
    }

    #[test]
    fn deserializes_wrapped_and_unwrapped_values() {
        assert_eq!(
            deserialize_object::<i64>(&json!({"Object": 42})).unwrap(),
            Some(42)
        );
        assert_eq!(
            deserialize_object::<i64>(&json!({"Object": null})).unwrap(),
            None
        );
        assert_eq!(deserialize_object::<i64>(&Value::Null).unwrap(), None);
        assert_eq!(
            deserialize_object::<User>(&json!({"Name": "Jane"})).unwrap(),
            Some(User {
                name: "Jane".into()
            })
        );
        assert!(deserialize_object::<i64>(&json!({"Object": "x"})).is_err());
    }

    #[test]
    fn parses_results_like_csharp() {
        let result = CompareExchangeResult::<String>::parse(Some(
            br#"{"Index":7,"Successful":true,"Value":{"Object":"Karmel"}}"#,
        ))
        .unwrap();
        assert_eq!(
            result,
            CompareExchangeResult {
                value: Some("Karmel".to_owned()),
                index: 7,
                successful: true
            }
        );
        let result = CompareExchangeResult::<String>::parse(Some(br#"{"Index":7}"#)).unwrap();
        assert!(!result.successful && result.value.is_none());
        match CompareExchangeResult::<String>::parse(Some(br#"{"Successful":true}"#)) {
            Err(Error::InvalidData { message, .. }) => {
                assert_eq!(message, "Response is invalid. Index is missing.")
            }
            other => panic!("{other:?}"),
        }
        assert!(CompareExchangeResult::<String>::parse(None).is_err());
    }

    #[test]
    fn validates_expires_metadata_like_csharp() {
        let check = |value: Value| {
            let mut metadata = Map::new();
            metadata.insert("@expires".into(), value);
            validate_metadata_for_put("k", &metadata)
        };
        assert!(check(json!("2030-01-01T00:00:00.0000000Z")).is_ok());
        match check(Value::Null) {
            Err(Error::InvalidArgument { message }) => assert_eq!(
                message,
                "The value of @expires metadata for compare exchange 'k' is null."
            ),
            other => panic!("{other:?}"),
        }
        match check(json!(5)) {
            Err(Error::InvalidArgument { message }) => assert_eq!(
                message,
                "The type of @expires metadata for compare exchange 'k' is not valid. Use the following type: DateTime or String"
            ),
            other => panic!("{other:?}"),
        }
        assert!(validate_metadata_for_put("k", &Map::new()).is_ok());
    }
}
