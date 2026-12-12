//! Port of `Raven.Client/Documents/Operations/Counters/CounterBatch.cs`
//! (`DocumentCountersOperation`, `CounterOperation`, `CounterOperationType`; `CounterBatch`
//! arrives with `CounterBatchOperation` in Phase 4).

use serde::{Deserialize, Serialize};
use std::fmt;

/// Port of `CounterOperationType`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[non_exhaustive]
pub enum CounterOperationType {
    /// `None`.
    None,
    /// `Increment`: adds the delta to the counter, creating it if needed.
    Increment,
    /// `Delete`: deletes the counter.
    Delete,
    /// `Get`: reads the counter.
    Get,
    /// `Put`: sets the counter (used internally by the server).
    Put,
    /// `GetAll`: reads every counter of the document.
    GetAll,
    /// A type this client version doesn't know.
    Unknown(String),
}

impl CounterOperationType {
    /// The wire name.
    pub fn as_str(&self) -> &str {
        match self {
            CounterOperationType::None => "None",
            CounterOperationType::Increment => "Increment",
            CounterOperationType::Delete => "Delete",
            CounterOperationType::Get => "Get",
            CounterOperationType::Put => "Put",
            CounterOperationType::GetAll => "GetAll",
            CounterOperationType::Unknown(value) => value,
        }
    }
}

impl From<String> for CounterOperationType {
    fn from(value: String) -> Self {
        match value.as_str() {
            "None" => CounterOperationType::None,
            "Increment" => CounterOperationType::Increment,
            "Delete" => CounterOperationType::Delete,
            "Get" => CounterOperationType::Get,
            "Put" => CounterOperationType::Put,
            "GetAll" => CounterOperationType::GetAll,
            _ => CounterOperationType::Unknown(value),
        }
    }
}

impl From<CounterOperationType> for String {
    fn from(value: CounterOperationType) -> Self {
        value.as_str().to_owned()
    }
}

impl fmt::Display for CounterOperationType {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Port of `CounterOperation`: one operation on one counter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CounterOperation {
    /// Port of `Type`.
    #[serde(rename = "Type")]
    pub operation_type: CounterOperationType,
    /// Port of `CounterName`; unused for [`CounterOperationType::GetAll`].
    pub counter_name: Option<String>,
    /// Port of `Delta`: the increment (default 1), used by
    /// [`CounterOperationType::Increment`].
    #[serde(default = "default_delta")]
    pub delta: i64,
}

fn default_delta() -> i64 {
    1
}

impl CounterOperation {
    /// An operation of the given type on `counter_name`, with a delta of 1.
    pub fn new(operation_type: CounterOperationType, counter_name: impl Into<String>) -> Self {
        Self {
            operation_type,
            counter_name: Some(counter_name.into()),
            delta: 1,
        }
    }

    /// Increments `counter_name` by `delta`.
    pub fn increment(counter_name: impl Into<String>, delta: i64) -> Self {
        Self {
            delta,
            ..Self::new(CounterOperationType::Increment, counter_name)
        }
    }

    /// Deletes `counter_name`.
    pub fn delete(counter_name: impl Into<String>) -> Self {
        Self::new(CounterOperationType::Delete, counter_name)
    }

    /// Reads `counter_name`.
    pub fn get(counter_name: impl Into<String>) -> Self {
        Self::new(CounterOperationType::Get, counter_name)
    }
}

/// Port of `DocumentCountersOperation`: the counter operations on one document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DocumentCountersOperation {
    /// Port of `DocumentId`.
    pub document_id: String,
    /// Port of `Operations`.
    pub operations: Vec<CounterOperation>,
}

impl DocumentCountersOperation {
    /// The given operations on `document_id`.
    pub fn new(document_id: impl Into<String>, operations: Vec<CounterOperation>) -> Self {
        Self {
            document_id: document_id.into(),
            operations,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_json_like_csharp() {
        let operation = DocumentCountersOperation::new(
            "users/1",
            vec![
                CounterOperation::increment("likes", 5),
                CounterOperation::delete("dislikes"),
            ],
        );
        assert_eq!(
            serde_json::to_string(&operation).unwrap(),
            r#"{"DocumentId":"users/1","Operations":[{"Type":"Increment","CounterName":"likes","Delta":5},{"Type":"Delete","CounterName":"dislikes","Delta":1}]}"#
        );
        let parsed: CounterOperation =
            serde_json::from_str(r#"{"Type":"Get","CounterName":"x"}"#).unwrap();
        assert_eq!(parsed, CounterOperation::get("x"));
    }
}
