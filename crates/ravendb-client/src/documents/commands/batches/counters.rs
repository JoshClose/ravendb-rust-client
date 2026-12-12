//! Port of `Raven.Client/Documents/Commands/Batches/CountersBatchCommandData.cs`.

use super::command_data::{CommandData, CommandType, require_not_blank, to_raw};
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::counters::{
    CounterOperation, CounterOperationType, DocumentCountersOperation,
};
use crate::exceptions::Result;
use serde::Serialize;
use serde_json::value::RawValue;

/// `Counters`: increments or deletes counters of one document.
///
/// ```
/// use ravendb_client::documents::commands::batches::CountersBatchCommandData;
/// use ravendb_client::documents::operations::counters::CounterOperation;
///
/// let counters = CountersBatchCommandData::new(
///     "users/1",
///     vec![CounterOperation::increment("likes", 1)],
/// )?;
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct CountersBatchCommandData {
    id: String,
    counters: DocumentCountersOperation,
    from_etl: Option<bool>,
}

impl CountersBatchCommandData {
    /// Port of `CountersBatchCommandData(documentId, counterOperations)` (and the overload
    /// taking one operation).
    pub fn new(
        document_id: impl Into<String>,
        counter_operations: Vec<CounterOperation>,
    ) -> Result<Self> {
        let id = document_id.into();
        require_not_blank(&id, "documentId")?;
        Ok(Self {
            counters: DocumentCountersOperation::new(id.clone(), counter_operations),
            id,
            from_etl: None,
        })
    }

    /// Port of `Counters`.
    pub fn counters(&self) -> &DocumentCountersOperation {
        &self.counters
    }

    /// Port of `Counters.Operations.Add`: another operation on the same document (the
    /// session merges its counter changes into one command per document).
    pub(crate) fn add_operation(&mut self, operation: CounterOperation) {
        self.counters.operations.push(operation);
    }

    /// Port of `HasDelete`.
    pub fn has_delete(&self, counter_name: &str) -> bool {
        self.has_operation_of_type(&CounterOperationType::Delete, counter_name)
    }

    /// Port of `HasIncrement`.
    pub fn has_increment(&self, counter_name: &str) -> bool {
        self.has_operation_of_type(&CounterOperationType::Increment, counter_name)
    }

    fn has_operation_of_type(&self, operation_type: &CounterOperationType, name: &str) -> bool {
        self.counters.operations.iter().any(|op| {
            op.counter_name.as_deref() == Some(name) && op.operation_type == *operation_type
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct Json<'a> {
    id: &'a str,
    counters: &'a DocumentCountersOperation,
    #[serde(rename = "Type")]
    command_type: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    from_etl: Option<bool>,
}

impl CommandData for CountersBatchCommandData {
    fn id(&self) -> Option<&str> {
        Some(&self.id)
    }

    fn command_type(&self) -> CommandType {
        CommandType::Counters
    }

    fn to_json(&self, _conventions: &DocumentConventions) -> Result<Box<RawValue>> {
        to_raw(&Json {
            id: &self.id,
            counters: &self.counters,
            command_type: "Counters",
            from_etl: self.from_etl,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_json_like_csharp() {
        let command = CountersBatchCommandData::new(
            "users/1",
            vec![
                CounterOperation::increment("likes", 5),
                CounterOperation::delete("dislikes"),
            ],
        )
        .unwrap();
        assert_eq!(
            command
                .to_json(&DocumentConventions::default())
                .unwrap()
                .get(),
            r#"{"Id":"users/1","Counters":{"DocumentId":"users/1","Operations":[{"Type":"Increment","CounterName":"likes","Delta":5},{"Type":"Delete","CounterName":"dislikes","Delta":1}]},"Type":"Counters"}"#
        );
        assert!(command.has_increment("likes"));
        assert!(command.has_delete("dislikes"));
        assert!(!command.has_delete("likes"));
        assert!(CountersBatchCommandData::new(" ", vec![]).is_err());
    }
}
