//! Port of `Raven.Client/Documents/Session/DocumentsChanges.cs`.

use serde_json::Value;
use std::fmt;

/// Port of `DocumentsChanges`: one change of a tracked document, as `what_changed` reports
/// it.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct DocumentsChanges {
    /// Port of `FieldOldValue`: the value before the change (`None` for added fields and
    /// documents).
    pub field_old_value: Option<Value>,
    /// Port of `FieldNewValue`: the value after the change (`None` for removed fields).
    pub field_new_value: Option<Value>,
    /// Port of `Change`.
    pub change: ChangeType,
    /// Port of `FieldName`: the property that changed; empty for document-level changes.
    pub field_name: String,
    /// Port of `FieldPath`: the path of the object holding the property (`Address`,
    /// `Lines[2]`), empty at the top level.
    pub field_path: String,
}

impl DocumentsChanges {
    /// A change of the whole document (added or deleted).
    pub(crate) fn document(change: ChangeType) -> Self {
        let (old, new) = match change {
            // C# fills both with string.Empty for deletions.
            ChangeType::DocumentDeleted => (
                Some(Value::String(String::new())),
                Some(Value::String(String::new())),
            ),
            _ => (None, None),
        };
        Self {
            field_old_value: old,
            field_new_value: new,
            change,
            field_name: String::new(),
            field_path: String::new(),
        }
    }

    pub(crate) fn field(
        field_path: &str,
        field_name: &str,
        new_value: Option<&Value>,
        old_value: Option<&Value>,
        change: ChangeType,
    ) -> Self {
        Self {
            field_old_value: old_value.cloned(),
            field_new_value: new_value.cloned(),
            change,
            field_name: field_name.to_owned(),
            field_path: field_path.to_owned(),
        }
    }

    /// Port of `FieldFullName`: the path and the property name joined with a dot.
    pub fn field_full_name(&self) -> String {
        if self.field_path.is_empty() {
            self.field_name.clone()
        } else {
            format!("{}.{}", self.field_path, self.field_name)
        }
    }
}

/// Port of `DocumentsChanges.ChangeType`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ChangeType {
    /// The document is deleted in the session.
    DocumentDeleted,
    /// The document is new in the session.
    DocumentAdded,
    /// A property has a different value.
    FieldChanged,
    /// A property was added.
    NewField,
    /// A property was removed.
    RemovedField,
    /// An array element has a different value.
    ArrayValueChanged,
    /// An array grew.
    ArrayValueAdded,
    /// An array shrank.
    ArrayValueRemoved,
}

impl fmt::Display for ChangeType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            ChangeType::DocumentDeleted => "DocumentDeleted",
            ChangeType::DocumentAdded => "DocumentAdded",
            ChangeType::FieldChanged => "FieldChanged",
            ChangeType::NewField => "NewField",
            ChangeType::RemovedField => "RemovedField",
            ChangeType::ArrayValueChanged => "ArrayValueChanged",
            ChangeType::ArrayValueAdded => "ArrayValueAdded",
            ChangeType::ArrayValueRemoved => "ArrayValueRemoved",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn full_names_join_the_path() {
        let top = DocumentsChanges::field("", "Name", None, None, ChangeType::NewField);
        assert_eq!(top.field_full_name(), "Name");
        let nested =
            DocumentsChanges::field("Address", "City", None, None, ChangeType::FieldChanged);
        assert_eq!(nested.field_full_name(), "Address.City");
        let deleted = DocumentsChanges::document(ChangeType::DocumentDeleted);
        assert_eq!(deleted.field_new_value, Some(Value::String(String::new())));
        assert_eq!(deleted.change.to_string(), "DocumentDeleted");
        assert_eq!(
            DocumentsChanges::document(ChangeType::DocumentAdded).field_old_value,
            None
        );
    }
}
