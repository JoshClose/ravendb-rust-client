//! Port of `Raven.Client/Json/BlittableOperation.cs` (`EntityChanged`, `CompareBlittable`,
//! `CompareBlittableArray`, `CompareValues`) over `serde_json::Value`. It lives with the
//! session, its only user.
//!
//! Differences forced by serde rather than chosen:
//!
//! - Numbers compare as C#'s `CompareValues` does for blittable numbers: an integer equals a
//!   float with the same whole value (serde writes an `f64` field as `1.0` where another
//!   client wrote `1`), and floats are equal within one unit in the last place. Array elements
//!   get the same treatment (C# compares them with `Equals`, which is lenient one way only).
//! - The property order of the new document is serde's, as it is Newtonsoft's in C#.

use super::documents_changes::{ChangeType, DocumentsChanges};
use crate::constants::documents::metadata;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// The changes of every document, by id (C#'s `IDictionary<string, DocumentsChanges[]>`).
pub(crate) type ChangesById = HashMap<String, Vec<DocumentsChanges>>;

/// Port of `EntityChanged`: whether `new_document` differs from `snapshot` (the document as
/// last read from or written to the server; `None` for a new document). With `changes`, every
/// change is recorded under `id`; without, it stops at the first difference.
pub(crate) fn entity_changed(
    new_document: &Value,
    snapshot: Option<&Value>,
    id: &str,
    changes: Option<&mut ChangesById>,
) -> bool {
    match (snapshot, new_document) {
        (Some(Value::Object(original)), Value::Object(new)) => {
            let mut doc_changes = changes.is_some().then(Vec::new);
            let changed = compare_blittable("", original, new, doc_changes.as_mut());
            if let (Some(changes), Some(doc_changes)) = (changes, doc_changes)
                && !doc_changes.is_empty()
            {
                changes.insert(id.to_owned(), doc_changes);
                return true;
            }
            changed
        }
        _ => {
            if let Some(changes) = changes {
                changes.insert(
                    id.to_owned(),
                    vec![DocumentsChanges::document(ChangeType::DocumentAdded)],
                );
            }
            true
        }
    }
}

fn is_skipped_when_removed(name: &str) -> bool {
    name == metadata::LAST_MODIFIED || name == metadata::CHANGE_VECTOR || name == metadata::ID
}

fn is_skipped_when_present(name: &str) -> bool {
    name == metadata::LAST_MODIFIED
        || name == metadata::COLLECTION
        || name == metadata::CHANGE_VECTOR
        || name == metadata::ID
}

fn field_path_combine(path: &str, name: &str) -> String {
    if path.is_empty() {
        name.to_owned()
    } else {
        format!("{path}.{name}")
    }
}

fn new_change(
    doc_changes: &mut Option<&mut Vec<DocumentsChanges>>,
    field_path: &str,
    name: &str,
    new_value: Option<&Value>,
    old_value: Option<&Value>,
    change: ChangeType,
) {
    if let Some(doc_changes) = doc_changes.as_deref_mut() {
        doc_changes.push(DocumentsChanges::field(
            field_path, name, new_value, old_value, change,
        ));
    }
}

/// Port of `CompareBlittable`. Returns at the first difference when `doc_changes` is `None`;
/// otherwise records every difference and returns whether anything was recorded so far.
fn compare_blittable(
    field_path: &str,
    original: &Map<String, Value>,
    new: &Map<String, Value>,
    mut doc_changes: Option<&mut Vec<DocumentsChanges>>,
) -> bool {
    for (name, old_value) in original {
        if new.contains_key(name) || is_skipped_when_removed(name) {
            continue;
        }
        if doc_changes.is_none() {
            return true;
        }
        new_change(
            &mut doc_changes,
            field_path,
            name,
            None,
            Some(old_value),
            ChangeType::RemovedField,
        );
    }

    for (name, new_value) in new {
        if is_skipped_when_present(name) {
            continue;
        }
        let Some(old_value) = original.get(name) else {
            if doc_changes.is_none() {
                return true;
            }
            new_change(
                &mut doc_changes,
                field_path,
                name,
                Some(new_value),
                None,
                ChangeType::NewField,
            );
            continue;
        };

        match new_value {
            Value::Null => {
                if old_value.is_null() {
                    continue;
                }
                if doc_changes.is_none() {
                    return true;
                }
                new_change(
                    &mut doc_changes,
                    field_path,
                    name,
                    None,
                    Some(old_value),
                    ChangeType::FieldChanged,
                );
            }
            Value::Array(new_array) => {
                let Value::Array(old_array) = old_value else {
                    if doc_changes.is_none() {
                        return true;
                    }
                    new_change(
                        &mut doc_changes,
                        field_path,
                        name,
                        Some(new_value),
                        Some(old_value),
                        ChangeType::FieldChanged,
                    );
                    continue;
                };
                let changed = compare_blittable_array(
                    &field_path_combine(field_path, name),
                    old_array,
                    new_array,
                    doc_changes.as_deref_mut(),
                    name,
                );
                if doc_changes.is_none() && changed {
                    return true;
                }
            }
            Value::Object(new_object) => {
                let Value::Object(old_object) = old_value else {
                    if doc_changes.is_none() {
                        return true;
                    }
                    new_change(
                        &mut doc_changes,
                        field_path,
                        name,
                        Some(new_value),
                        Some(old_value),
                        ChangeType::FieldChanged,
                    );
                    continue;
                };
                let changed = compare_blittable(
                    &field_path_combine(field_path, name),
                    old_object,
                    new_object,
                    doc_changes.as_deref_mut(),
                );
                if doc_changes.is_none() && changed {
                    return true;
                }
            }
            _ => {
                if values_equal(old_value, new_value) {
                    continue;
                }
                if doc_changes.is_none() {
                    return true;
                }
                new_change(
                    &mut doc_changes,
                    field_path,
                    name,
                    Some(new_value),
                    Some(old_value),
                    ChangeType::FieldChanged,
                );
            }
        }
    }

    doc_changes.is_some_and(|changes| !changes.is_empty())
}

/// Port of `CompareBlittableArray`. `field_path` already ends with the property name.
fn compare_blittable_array(
    field_path: &str,
    old_array: &[Value],
    new_array: &[Value],
    mut doc_changes: Option<&mut Vec<DocumentsChanges>>,
    prop_name: &str,
) -> bool {
    // If we don't care about the changes.
    if old_array.len() != new_array.len() && doc_changes.is_none() {
        return true;
    }

    let mut position = 0;
    let mut changed = false;
    while position < old_array.len()
        && position < new_array.len()
        && (!changed || doc_changes.is_some())
    {
        let element_path = format!("{field_path}[{position}]");
        let old = &old_array[position];
        let new = &new_array[position];
        match old {
            Value::Object(old_object) => {
                if let Value::Object(new_object) = new {
                    changed |= compare_blittable(
                        &element_path,
                        old_object,
                        new_object,
                        doc_changes.as_deref_mut(),
                    );
                } else {
                    changed = true;
                    new_change(
                        &mut doc_changes,
                        &element_path,
                        prop_name,
                        Some(new),
                        Some(old),
                        ChangeType::ArrayValueChanged,
                    );
                }
            }
            Value::Array(old_inner) => {
                if let Value::Array(new_inner) = new {
                    changed |= compare_blittable_array(
                        &element_path,
                        old_inner,
                        new_inner,
                        doc_changes.as_deref_mut(),
                        prop_name,
                    );
                } else {
                    changed = true;
                    new_change(
                        &mut doc_changes,
                        &element_path,
                        prop_name,
                        Some(new),
                        Some(old),
                        ChangeType::ArrayValueChanged,
                    );
                }
            }
            Value::Null => {
                if !new.is_null() {
                    changed = true;
                    new_change(
                        &mut doc_changes,
                        &element_path,
                        prop_name,
                        Some(new),
                        Some(old),
                        ChangeType::ArrayValueChanged,
                    );
                }
            }
            _ => {
                if !values_equal(old, new) {
                    new_change(
                        &mut doc_changes,
                        &element_path,
                        prop_name,
                        Some(new),
                        Some(old),
                        ChangeType::ArrayValueChanged,
                    );
                    changed = true;
                }
            }
        }
        position += 1;
    }

    if doc_changes.is_none() {
        return changed;
    }

    // One of the arrays is larger than the other.
    for old in &old_array[position.min(old_array.len())..] {
        new_change(
            &mut doc_changes,
            field_path,
            prop_name,
            None,
            Some(old),
            ChangeType::ArrayValueRemoved,
        );
    }
    for new in &new_array[position.min(new_array.len())..] {
        new_change(
            &mut doc_changes,
            field_path,
            prop_name,
            Some(new),
            None,
            ChangeType::ArrayValueAdded,
        );
    }
    changed
}

/// Scalars compare by value, numbers as C#'s `CompareValues` compares blittable numbers.
pub(crate) fn values_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            if let (Some(x), Some(y)) = (x.as_i64(), y.as_i64()) {
                return x == y;
            }
            if let (Some(x), Some(y)) = (x.as_u64(), y.as_u64()) {
                return x == y;
            }
            match (x.is_f64(), y.is_f64()) {
                (true, true) => almost_equals(x.as_f64(), y.as_f64()),
                (true, false) => integer_equals_double(y, x.as_f64()),
                (false, true) => integer_equals_double(x, y.as_f64()),
                // An i64 and a u64 above i64::MAX.
                (false, false) => false,
            }
        }
        _ => a == b,
    }
}

/// `@double % 1 == 0 && @long.Equals((long)@double)`.
fn integer_equals_double(integer: &serde_json::Number, double: Option<f64>) -> bool {
    let Some(double) = double else {
        return false;
    };
    if double % 1.0 != 0.0 {
        return false;
    }
    match (integer.as_i64(), integer.as_u64()) {
        (Some(i), _) => i == double as i64,
        (None, Some(u)) => u == double as u64,
        _ => false,
    }
}

/// Sparrow's `AlmostEquals`: at most one unit in the last place apart.
fn almost_equals(a: Option<f64>, b: Option<f64>) -> bool {
    let (Some(a), Some(b)) = (a, b) else {
        return false;
    };
    if a == b {
        return true;
    }
    let (x, y) = (a.to_bits() as i64, b.to_bits() as i64);
    if (x < 0) != (y < 0) {
        return false;
    }
    (x - y).abs() <= 1
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn changes_of(old: Value, new: Value) -> Vec<DocumentsChanges> {
        let mut changes = ChangesById::new();
        let changed = entity_changed(&new, Some(&old), "docs/1", Some(&mut changes));
        let quick = entity_changed(&new, Some(&old), "docs/1", None);
        assert_eq!(changed, quick, "the quick check agrees with the full one");
        changes.remove("docs/1").unwrap_or_default()
    }

    #[test]
    fn new_documents_are_added() {
        let mut changes = ChangesById::new();
        assert!(entity_changed(&json!({}), None, "a", Some(&mut changes)));
        assert_eq!(changes["a"][0].change, ChangeType::DocumentAdded);
        assert!(entity_changed(&json!({}), None, "a", None));
    }

    #[test]
    fn fields_and_metadata() {
        let old = json!({ "Name": "A", "Gone": 1,
            "@metadata": { "@id": "x", "@change-vector": "A:1", "@last-modified": "t", "@collection": "Users" } });
        let new = json!({ "Name": "B", "Added": true,
            "@metadata": { "@collection": "Users", "Flag": 1 } });
        let changes = changes_of(old, new);
        // The order follows the JSON maps' iteration order (sorted, or insertion order with
        // serde_json's `preserve_order`), so compare as sets.
        let mut kinds: Vec<_> = changes
            .iter()
            .map(|c| (c.field_full_name(), c.change))
            .collect();
        kinds.sort_by(|a, b| a.0.cmp(&b.0));
        assert_eq!(
            kinds,
            vec![
                ("@metadata.Flag".to_owned(), ChangeType::NewField),
                ("Added".to_owned(), ChangeType::NewField),
                ("Gone".to_owned(), ChangeType::RemovedField),
                ("Name".to_owned(), ChangeType::FieldChanged),
            ]
        );
        let name = changes
            .iter()
            .find(|c| c.field_name == "Name")
            .expect("Name changed");
        assert_eq!(name.field_old_value, Some(json!("A")));
        assert_eq!(name.field_new_value, Some(json!("B")));
    }

    #[test]
    fn identical_documents_are_unchanged() {
        let doc = json!({ "A": [1, {"B": null}], "C": { "D": 1.5 } });
        assert!(changes_of(doc.clone(), doc).is_empty());
    }

    #[test]
    fn nulls_objects_and_type_changes() {
        let changes = changes_of(
            json!({ "A": 1, "B": null, "C": {"X": 1}, "D": [1], "E": "s" }),
            json!({ "A": null, "B": null, "C": 3, "D": {"Y": 1}, "E": [1] }),
        );
        assert_eq!(changes.len(), 4);
        assert!(changes.iter().all(|c| c.change == ChangeType::FieldChanged));
        assert_eq!(changes[0].field_new_value, None);
    }

    #[test]
    fn arrays_report_elements() {
        let changes = changes_of(
            json!({ "Tags": ["a", "b", "c"], "Lines": [{"Qty": 1}] }),
            json!({ "Tags": ["a", "x"], "Lines": [{"Qty": 2}, {"Qty": 3}] }),
        );
        let mut kinds: Vec<_> = changes
            .iter()
            .map(|c| (c.field_path.as_str(), c.field_name.as_str(), c.change))
            .collect();
        kinds.sort_by(|a, b| (a.0, a.1).cmp(&(b.0, b.1)));
        assert_eq!(
            kinds,
            vec![
                ("Lines", "Lines", ChangeType::ArrayValueAdded),
                ("Lines[0]", "Qty", ChangeType::FieldChanged),
                ("Tags", "Tags", ChangeType::ArrayValueRemoved),
                ("Tags[1]", "Tags", ChangeType::ArrayValueChanged),
            ]
        );
    }

    #[test]
    fn nested_arrays_and_nulls_in_arrays() {
        let changes = changes_of(
            json!({ "M": [[1, 2], null, {"A": 1}] }),
            json!({ "M": [[1, 3], 5, 7] }),
        );
        assert_eq!(changes.len(), 3);
        assert!(
            changes
                .iter()
                .all(|c| c.change == ChangeType::ArrayValueChanged)
        );
        assert_eq!(changes[0].field_path, "M[0][1]");
    }

    #[test]
    fn numbers_compare_numerically() {
        assert!(values_equal(&json!(1), &json!(1.0)));
        assert!(values_equal(&json!(1.0), &json!(1)));
        assert!(!values_equal(&json!(1), &json!(1.5)));
        assert!(values_equal(&json!(0.1 + 0.2), &json!(0.30000000000000004)));
        assert!(values_equal(&json!(u64::MAX), &json!(u64::MAX)));
        assert!(!values_equal(&json!(-1), &json!(u64::MAX)));
        assert!(!values_equal(&json!(1.0), &json!(-1.0)));
        assert!(!values_equal(&json!("1"), &json!(1)));
        assert!(
            changes_of(json!({ "S": 1, "A": [2] }), json!({ "S": 1.0, "A": [2.0] })).is_empty()
        );
        let next = f64::from_bits(1.5f64.to_bits() + 1);
        assert!(almost_equals(Some(1.5), Some(next)));
        assert!(!almost_equals(
            Some(1.5),
            Some(f64::from_bits(1.5f64.to_bits() + 2))
        ));
    }
}
