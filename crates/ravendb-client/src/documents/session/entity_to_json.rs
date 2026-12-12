//! Entities to documents and back: the session parts of C#'s `EntityToBlittable`,
//! `SessionBlittableJsonConverter`, `BlittableJsonConverterBase.TryRemoveIdentityProperty`
//! and `BlittableJsonConverterWithMissingProperties` (`Raven.Client/Json/Serialization/...`),
//! over serde.
//!
//! Unknown-field preservation (C#'s `PreserveDocumentPropertiesNotFoundOnModel`): serde has
//! no reflection, so the fields of a stored document that the model doesn't have are found by
//! serializing the entity right after it was deserialized and comparing the two (objects are
//! compared recursively, arrays are not). They are put back into the document on save,
//! unless the entity now has a value for them.

use crate::constants::documents::metadata;
use crate::exceptions::{Error, Result};
use serde::de::DeserializeOwned;
use serde_json::{Map, Value};

/// Fields of a stored document that the model dropped, recursively.
#[derive(Debug, Default, Clone, PartialEq)]
pub(crate) struct UnknownFields {
    fields: Map<String, Value>,
    nested: Vec<(String, UnknownFields)>,
}

impl UnknownFields {
    /// The fields of `original` (a stored document) that a serde round trip dropped from
    /// `reserialized`; `None` if there are none.
    pub(crate) fn find(original: &Value, reserialized: &Value) -> Option<Self> {
        match (original, reserialized) {
            (Value::Object(original), Value::Object(reserialized)) => {
                Self::find_in(original, reserialized, true)
            }
            _ => None,
        }
    }

    fn find_in(
        original: &Map<String, Value>,
        reserialized: &Map<String, Value>,
        top_level: bool,
    ) -> Option<Self> {
        let mut unknown = Self::default();
        for (name, value) in original {
            if top_level && name == metadata::KEY {
                continue;
            }
            match (reserialized.get(name), value) {
                (None, _) => {
                    unknown.fields.insert(name.clone(), value.clone());
                }
                (Some(Value::Object(reserialized)), Value::Object(original)) => {
                    if let Some(nested) = Self::find_in(original, reserialized, false) {
                        unknown.nested.push((name.clone(), nested));
                    }
                }
                _ => {}
            }
        }
        (!unknown.fields.is_empty() || !unknown.nested.is_empty()).then_some(unknown)
    }

    /// Puts the unknown fields back into a document body, without overwriting anything the
    /// entity wrote.
    pub(crate) fn merge_into(&self, target: &mut Map<String, Value>) {
        for (name, value) in &self.fields {
            target.entry(name.clone()).or_insert_with(|| value.clone());
        }
        for (name, nested) in &self.nested {
            if let Some(Value::Object(target)) = target.get_mut(name) {
                nested.merge_into(target);
            }
        }
    }
}

/// Turns a serialized entity into a document body: the identity property is removed (C#'s
/// `TryRemoveIdentityProperty`) and unknown fields are put back. Fails when the entity
/// doesn't serialize to a JSON object.
pub(crate) fn to_document_body(
    value: Value,
    identity_property: Option<&str>,
    unknown: Option<&UnknownFields>,
    id: &str,
    type_name: &str,
) -> Result<Map<String, Value>> {
    let Value::Object(mut body) = value else {
        return Err(Error::invalid_operation(format!(
            "Cannot store '{id}': {type_name} doesn't serialize to a JSON object. Documents are JSON objects; wrap the value in a struct."
        )));
    };
    if let Some(property) = identity_property {
        body.remove(property);
    }
    if let Some(unknown) = unknown {
        unknown.merge_into(&mut body);
    }
    Ok(body)
}

/// A document body with its metadata.
pub(crate) fn with_metadata(mut body: Map<String, Value>, metadata: &Map<String, Value>) -> Value {
    body.insert(metadata::KEY.to_owned(), Value::Object(metadata.clone()));
    Value::Object(body)
}

/// Deserializes a document (body plus `@metadata`) into `T`.
pub(crate) fn deserialize_entity<T: DeserializeOwned>(document: &Value, id: &str) -> Result<T> {
    T::deserialize(document).map_err(|e| {
        Error::deserialization(
            &format!("document '{id}' as {}", std::any::type_name::<T>()),
            e,
        )
    })
}

/// The metadata of a document (empty when it has none).
pub(crate) fn metadata_of(document: &Value) -> Map<String, Value> {
    match document.get(metadata::KEY) {
        Some(Value::Object(metadata)) => metadata.clone(),
        _ => Map::new(),
    }
}

/// Port of `DocumentInfo.GetNewDocumentInfo`: the id and change vector of a document from the
/// server, which must have them.
pub(crate) fn id_and_change_vector(document: &Value) -> Result<(String, String)> {
    let Some(Value::Object(meta)) = document.get(metadata::KEY) else {
        return Err(Error::invalid_operation("Document must have a metadata"));
    };
    let Some(id) = meta.get(metadata::ID).and_then(Value::as_str) else {
        return Err(Error::invalid_operation("Document must have an id"));
    };
    let Some(change_vector) = meta.get(metadata::CHANGE_VECTOR).and_then(Value::as_str) else {
        return Err(Error::invalid_operation(format!(
            "Document {id} must have a Change Vector"
        )));
    };
    Ok((id.to_owned(), change_vector.to_owned()))
}

/// Whether a document's metadata says it is a conflict (`@metadata.@conflict`).
pub(crate) fn is_conflict(document: &Value) -> bool {
    document
        .get(metadata::KEY)
        .and_then(|m| m.get(metadata::CONFLICT))
        .and_then(Value::as_bool)
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn unknown_fields_are_found_and_merged() {
        let original = json!({
            "Name": "A", "Extra": 1, "Address": { "City": "X", "Zip": "1" }, "Tags": [1],
            "@metadata": { "@id": "a" }
        });
        let reserialized =
            json!({ "Id": "a", "Name": "A", "Address": { "City": "X" }, "Tags": [] });
        let unknown = UnknownFields::find(&original, &reserialized).expect("some");
        let mut body = Map::new();
        body.insert("Name".into(), json!("B"));
        body.insert("Address".into(), json!({ "City": "Y" }));
        unknown.merge_into(&mut body);
        assert_eq!(
            Value::Object(body),
            json!({ "Name": "B", "Extra": 1, "Address": { "City": "Y", "Zip": "1" } })
        );
        assert_eq!(UnknownFields::find(&reserialized, &reserialized), None);
        assert_eq!(UnknownFields::find(&json!([1]), &json!({})), None);

        let mut written = Map::new();
        written.insert("Extra".into(), json!(2));
        unknown.merge_into(&mut written);
        assert_eq!(written["Extra"], json!(2), "the entity's value wins");
    }

    #[test]
    fn bodies_drop_the_identity_property() {
        let body = to_document_body(
            json!({ "Id": "x", "Name": "A" }),
            Some("Id"),
            None,
            "x",
            "T",
        )
        .expect("object");
        assert_eq!(Value::Object(body.clone()), json!({ "Name": "A" }));
        let document = with_metadata(body, &metadata_of(&json!({ "@metadata": { "k": 1 } })));
        assert_eq!(document, json!({ "Name": "A", "@metadata": { "k": 1 } }));
        let error = to_document_body(json!(3), None, None, "x", "u8").expect_err("not an object");
        assert!(error.to_string().contains("JSON object"));
    }

    #[test]
    fn document_info_needs_id_and_change_vector() {
        assert!(id_and_change_vector(&json!({})).is_err());
        assert!(id_and_change_vector(&json!({ "@metadata": {} })).is_err());
        assert!(id_and_change_vector(&json!({ "@metadata": { "@id": "a" } })).is_err());
        assert_eq!(
            id_and_change_vector(&json!({ "@metadata": { "@id": "a", "@change-vector": "A:1" } }))
                .expect("valid"),
            ("a".to_owned(), "A:1".to_owned())
        );
        assert!(is_conflict(&json!({ "@metadata": { "@conflict": true } })));
        assert!(!is_conflict(&json!({})));
        let value: i32 = deserialize_entity(&json!(5), "x").expect("number");
        assert_eq!(value, 5);
        assert!(deserialize_entity::<i32>(&json!("no"), "x").is_err());
    }
}
