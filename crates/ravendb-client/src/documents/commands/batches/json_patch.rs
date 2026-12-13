//! Port of `Raven.Client/Documents/Commands/Batches/JsonPatchCommandData.cs`.
//!
//! C# takes `Microsoft.AspNetCore.JsonPatch.JsonPatchDocument`; [`JsonPatchDocument`] and
//! [`JsonPatchOperation`] stand in for it and serialize the operations as that library does
//! (RFC 6902, with `value` written for `add`, `replace` and `test`, and `from` for `move` and
//! `copy`).

use super::command_data::{CommandData, CommandType, document_to_raw, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::session::AdvancedSessionOperations;
use crate::exceptions::Result;
use serde::Serialize;
use serde_json::value::RawValue;

/// The kind of a [`JsonPatchOperation`] (RFC 6902 `op`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum JsonPatchOperationType {
    /// `add`.
    Add,
    /// `remove`.
    Remove,
    /// `replace`.
    Replace,
    /// `move`.
    Move,
    /// `copy`.
    Copy,
    /// `test`.
    Test,
}

impl JsonPatchOperationType {
    fn as_str(self) -> &'static str {
        match self {
            JsonPatchOperationType::Add => "add",
            JsonPatchOperationType::Remove => "remove",
            JsonPatchOperationType::Replace => "replace",
            JsonPatchOperationType::Move => "move",
            JsonPatchOperationType::Copy => "copy",
            JsonPatchOperationType::Test => "test",
        }
    }
}

/// One RFC 6902 operation, built with the [`JsonPatchDocument`] methods.
#[derive(Debug, Clone)]
pub struct JsonPatchOperation {
    op: JsonPatchOperationType,
    path: String,
    from: Option<String>,
    value: Option<Box<RawValue>>,
}

impl JsonPatchOperation {
    /// `op`.
    pub fn op(&self) -> JsonPatchOperationType {
        self.op
    }

    /// `path`: a JSON pointer such as `/Name`.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// `from`, for `move` and `copy`.
    pub fn from(&self) -> Option<&str> {
        self.from.as_deref()
    }

    /// `value`, for `add`, `replace` and `test`.
    pub fn value(&self) -> Option<&RawValue> {
        self.value.as_deref()
    }
}

impl JsonPatchOperation {
    fn with_value<T: Serialize + ?Sized>(
        op: JsonPatchOperationType,
        path: impl Into<String>,
        value: &T,
    ) -> Result<Self> {
        Ok(Self {
            op,
            path: path.into(),
            from: None,
            value: Some(document_to_raw(value, "the JSON patch value")?),
        })
    }

    fn with_from(
        op: JsonPatchOperationType,
        from: impl Into<String>,
        path: impl Into<String>,
    ) -> Self {
        Self {
            op,
            path: path.into(),
            from: Some(from.into()),
            value: None,
        }
    }
}

/// The operations of a JSON patch (C#'s `JsonPatchDocument`), applied in order.
///
/// ```
/// use ravendb_client::documents::commands::batches::JsonPatchDocument;
///
/// let patch = JsonPatchDocument::new()
///     .add("/Name", &"Jane")?
///     .remove("/Nickname");
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Default)]
pub struct JsonPatchDocument {
    operations: Vec<JsonPatchOperation>,
}

impl JsonPatchDocument {
    /// An empty patch.
    pub fn new() -> Self {
        Self::default()
    }

    fn operation(mut self, operation: JsonPatchOperation) -> Self {
        self.operations.push(operation);
        self
    }

    /// `add`: adds `value` at `path` (or inserts it in an array).
    pub fn add<T: Serialize + ?Sized>(self, path: impl Into<String>, value: &T) -> Result<Self> {
        Ok(self.operation(JsonPatchOperation::with_value(
            JsonPatchOperationType::Add,
            path,
            value,
        )?))
    }

    /// `remove`: removes what is at `path`.
    pub fn remove(self, path: impl Into<String>) -> Self {
        self.operation(JsonPatchOperation {
            op: JsonPatchOperationType::Remove,
            path: path.into(),
            from: None,
            value: None,
        })
    }

    /// `replace`: replaces what is at `path` with `value`.
    pub fn replace<T: Serialize + ?Sized>(
        self,
        path: impl Into<String>,
        value: &T,
    ) -> Result<Self> {
        Ok(self.operation(JsonPatchOperation::with_value(
            JsonPatchOperationType::Replace,
            path,
            value,
        )?))
    }

    /// `move`: moves what is at `from` to `path`.
    pub fn move_to(self, from: impl Into<String>, path: impl Into<String>) -> Self {
        self.operation(JsonPatchOperation::with_from(
            JsonPatchOperationType::Move,
            from,
            path,
        ))
    }

    /// `copy`: copies what is at `from` to `path`.
    pub fn copy_to(self, from: impl Into<String>, path: impl Into<String>) -> Self {
        self.operation(JsonPatchOperation::with_from(
            JsonPatchOperationType::Copy,
            from,
            path,
        ))
    }

    /// `test`: fails the patch unless what is at `path` equals `value`.
    pub fn test<T: Serialize + ?Sized>(self, path: impl Into<String>, value: &T) -> Result<Self> {
        Ok(self.operation(JsonPatchOperation::with_value(
            JsonPatchOperationType::Test,
            path,
            value,
        )?))
    }

    /// The operations, in order.
    pub fn operations(&self) -> &[JsonPatchOperation] {
        &self.operations
    }

    /// These operations, then `other`'s (how the session merges its JSON patches of one
    /// document: C#'s `TryMergeJsonPatches`).
    pub(crate) fn append(mut self, other: JsonPatchDocument) -> Self {
        self.operations.extend(other.operations);
        self
    }
}

/// `{"value":…,"path":…,"op":…,"from":…}` in Newtonsoft's order for the ASP.NET Core type.
#[derive(Serialize)]
struct OperationJson<'a> {
    #[serde(skip_serializing_if = "Option::is_none")]
    value: Option<&'a RawValue>,
    path: &'a str,
    op: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    from: Option<&'a str>,
}

impl<'a> From<&'a JsonPatchOperation> for OperationJson<'a> {
    fn from(operation: &'a JsonPatchOperation) -> Self {
        let has_value = matches!(
            operation.op,
            JsonPatchOperationType::Add
                | JsonPatchOperationType::Replace
                | JsonPatchOperationType::Test
        );
        let has_from = matches!(
            operation.op,
            JsonPatchOperationType::Move | JsonPatchOperationType::Copy
        );
        // The constructors set `value` for add, replace and test and `from` for move and copy.
        Self {
            value: operation.value.as_deref().filter(|_| has_value),
            path: &operation.path,
            op: operation.op.as_str(),
            from: operation.from.as_deref().filter(|_| has_from),
        }
    }
}

/// `JsonPatch`: applies an RFC 6902 JSON patch to a document.
#[derive(Debug, Clone)]
pub struct JsonPatchCommandData {
    id: String,
    json_patch: JsonPatchDocument,
    return_document: bool,
}

impl JsonPatchCommandData {
    /// Port of `JsonPatchCommandData(id, patch)`.
    pub fn new(id: impl Into<String>, patch: JsonPatchDocument) -> Self {
        Self {
            id: id.into(),
            json_patch: patch,
            return_document: false,
        }
    }

    /// Port of `JsonPatch`.
    pub fn json_patch(&self) -> &JsonPatchDocument {
        &self.json_patch
    }
}

impl CommandData for JsonPatchCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn command_type(&self) -> CommandType {
        CommandType::JsonPatch
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Operations<'a> {
            operations: Vec<OperationJson<'a>>,
        }
        #[derive(Serialize)]
        #[serde(rename_all = "PascalCase")]
        struct Json<'a> {
            id: &'a str,
            change_vector: Option<&'a str>,
            json_patch: Operations<'a>,
            return_document: bool,
            #[serde(rename = "Type")]
            command_type: &'static str,
        }
        to_raw(&Json {
            id: &self.id,
            change_vector: None,
            json_patch: Operations {
                operations: self.json_patch.operations.iter().map(Into::into).collect(),
            },
            return_document: self.return_document,
            command_type: "JsonPatch",
        })
    }

    /// Port of `OnBeforeSaveChanges`: `ReturnDocument = session.IsLoaded(Id)`, so the
    /// session can update the entity it tracks with the patched document.
    fn on_before_save_changes(&mut self, session: &AdvancedSessionOperations) -> Result<()> {
        self.return_document = session.is_loaded(&self.id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_json_like_csharp() {
        let conventions = DocumentConventions::default();
        let command = JsonPatchCommandData::new(
            "users/1",
            JsonPatchDocument::new()
                .add("/Name", "x")
                .unwrap()
                .remove("/Age"),
        );
        assert_eq!(
            command.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","ChangeVector":null,"JsonPatch":{"Operations":[{"value":"x","path":"/Name","op":"add"},{"path":"/Age","op":"remove"}]},"ReturnDocument":false,"Type":"JsonPatch"}"#
        );
        let command = JsonPatchCommandData::new(
            "users/1",
            JsonPatchDocument::new()
                .move_to("/A", "/B")
                .copy_to("/B", "/C")
                .test("/C", &serde_json::Value::Null)
                .unwrap(),
        );
        assert_eq!(
            command.to_json(&conventions).unwrap().get(),
            r#"{"Id":"users/1","ChangeVector":null,"JsonPatch":{"Operations":[{"path":"/B","op":"move","from":"/A"},{"path":"/C","op":"copy","from":"/B"},{"value":null,"path":"/C","op":"test"}]},"ReturnDocument":false,"Type":"JsonPatch"}"#
        );
    }
}
