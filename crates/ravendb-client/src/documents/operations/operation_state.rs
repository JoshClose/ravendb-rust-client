//! Port of `Raven.Client/Documents/Operations/OperationState.cs` (`OperationState`,
//! `OperationStatus`, `IOperationResult`), `OperationExceptionResult.cs`,
//! `OperationMultipleExceptionsResult.cs`, `BulkOperationResult.cs` and
//! `IOperationProgress.cs`.
//!
//! C# deserializes results and progress to their .NET types through the `$type` property;
//! here they become [`OperationResult`] and [`OperationProgress`] variants, with `Other`
//! holding the JSON of types this client doesn't model yet (compaction, backup, …).

use crate::documents::smuggler::{
    OfflineMigrationProgress, OfflineMigrationResult, ShardedSmugglerProgress,
    ShardedSmugglerResult, SmugglerProgress, SmugglerResult,
};
use serde::{Deserialize, Deserializer};
use serde_json::Value;
use std::fmt;

/// Port of `OperationStatus`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Deserialize)]
#[serde(from = "String")]
#[non_exhaustive]
pub enum OperationStatus {
    /// `InProgress`.
    InProgress,
    /// `Completed`.
    Completed,
    /// `Faulted`: the result is an [`OperationExceptionResult`].
    Faulted,
    /// `Canceled`: the operation was killed.
    Canceled,
    /// A status this client version doesn't know.
    Unknown(String),
}

impl From<String> for OperationStatus {
    fn from(value: String) -> Self {
        match value.as_str() {
            "InProgress" => OperationStatus::InProgress,
            "Completed" => OperationStatus::Completed,
            "Faulted" => OperationStatus::Faulted,
            "Canceled" => OperationStatus::Canceled,
            _ => OperationStatus::Unknown(value),
        }
    }
}

impl fmt::Display for OperationStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            OperationStatus::InProgress => "InProgress",
            OperationStatus::Completed => "Completed",
            OperationStatus::Faulted => "Faulted",
            OperationStatus::Canceled => "Canceled",
            OperationStatus::Unknown(value) => value,
        })
    }
}

/// Port of `OperationState`: what `GET /operations/state` returns.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OperationState {
    /// Port of `Result`, set once the operation completed or faulted.
    #[serde(default)]
    pub result: Option<OperationResult>,
    /// Port of `Progress`, while the operation runs.
    #[serde(default)]
    pub progress: Option<OperationProgress>,
    /// Port of `Status`.
    pub status: OperationStatus,
}

/// The .NET type of a result or progress, without the assembly (`$type` is
/// `Namespace.Type, Assembly`).
fn dotnet_type(value: &Value) -> Option<&str> {
    let full = value.get("$type")?.as_str()?;
    Some(full.split(',').next().unwrap_or(full).trim())
}

/// Deserializes `value` as `T`, or keeps it as JSON if it doesn't fit.
fn typed<T: serde::de::DeserializeOwned>(value: Value) -> Result<T, Value> {
    serde_json::from_value(value.clone()).map_err(|_| value)
}

/// Port of `IOperationResult`: the result of a completed (or faulted) operation.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OperationResult {
    /// `BulkOperationResult`: patch and delete by query.
    Bulk(BulkOperationResult),
    /// `OperationExceptionResult`: why the operation faulted.
    Exception(OperationExceptionResult),
    /// `OperationMultipleExceptionsResult`.
    MultipleExceptions(OperationMultipleExceptionsResult),
    /// `SmugglerResult`: exports and imports.
    Smuggler(Box<SmugglerResult>),
    /// `ShardedSmugglerResult`: exports and imports of a sharded database.
    ShardedSmuggler(Box<ShardedSmugglerResult>),
    /// `OfflineMigrationResult`.
    OfflineMigration(Box<OfflineMigrationResult>),
    /// Any other result, as the server sent it (with its `$type`).
    Other(Value),
}

impl OperationResult {
    /// Port of `IOperationResult.Message`.
    pub fn message(&self) -> Option<&str> {
        match self {
            OperationResult::Bulk(result) => result.message.as_deref(),
            OperationResult::Exception(result) => result.message.as_deref(),
            OperationResult::MultipleExceptions(result) => result.message.as_deref(),
            OperationResult::Other(value) => value.get("Message").and_then(Value::as_str),
            // The server leaves `SmugglerResult.Message` out of its JSON.
            OperationResult::Smuggler(_)
            | OperationResult::ShardedSmuggler(_)
            | OperationResult::OfflineMigration(_) => None,
        }
    }

    /// The bulk result, if this is one.
    pub fn as_bulk(&self) -> Option<&BulkOperationResult> {
        match self {
            OperationResult::Bulk(result) => Some(result),
            _ => None,
        }
    }

    /// The export or import result, if this is one.
    pub fn as_smuggler(&self) -> Option<&SmugglerResult> {
        match self {
            OperationResult::Smuggler(result) => Some(result),
            OperationResult::OfflineMigration(result) => Some(&result.smuggler),
            _ => None,
        }
    }

    fn from_value(value: Value) -> Self {
        let result = match dotnet_type(&value) {
            Some("Raven.Client.Documents.Operations.BulkOperationResult") => {
                typed::<BulkOperationResult>(value).map(OperationResult::Bulk)
            }
            Some("Raven.Client.Documents.Operations.OperationExceptionResult") => {
                typed::<OperationExceptionResult>(value).map(OperationResult::Exception)
            }
            Some("Raven.Client.Documents.Operations.OperationMultipleExceptionsResult") => {
                typed::<OperationMultipleExceptionsResult>(value)
                    .map(OperationResult::MultipleExceptions)
            }
            Some("Raven.Client.Documents.Smuggler.SmugglerResult") => {
                typed::<SmugglerResult>(value).map(|r| OperationResult::Smuggler(Box::new(r)))
            }
            Some("Raven.Client.Documents.Smuggler.ShardedSmugglerResult") => {
                typed::<ShardedSmugglerResult>(value)
                    .map(|r| OperationResult::ShardedSmuggler(Box::new(r)))
            }
            Some("Raven.Client.Documents.Smuggler.OfflineMigrationResult") => {
                typed::<OfflineMigrationResult>(value)
                    .map(|r| OperationResult::OfflineMigration(Box::new(r)))
            }
            _ => Err(value),
        };
        result.unwrap_or_else(OperationResult::Other)
    }
}

impl<'de> Deserialize<'de> for OperationResult {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Value::deserialize(deserializer).map(OperationResult::from_value)
    }
}

/// Port of `BulkOperationResult`: what patch and delete by query report.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BulkOperationResult {
    /// Port of `Total`: the items processed.
    #[serde(default)]
    pub total: i64,
    /// Port of `DocumentsProcessed`.
    #[serde(default)]
    pub documents_processed: i64,
    /// Port of `AttachmentsProcessed`.
    #[serde(default)]
    pub attachments_processed: i64,
    /// Port of `CountersProcessed`.
    #[serde(default)]
    pub counters_processed: i64,
    /// Port of `TimeSeriesProcessed`.
    #[serde(default)]
    pub time_series_processed: i64,
    /// Port of `Query`.
    #[serde(default)]
    pub query: Option<String>,
    /// Port of `Message`, such as `Processed 3 items.`.
    #[serde(default)]
    pub message: Option<String>,
    /// Port of `Details` (with `details=true`): C#'s `PatchDetails` (`Id`, `ChangeVector`,
    /// `Status`) or `DeleteDetails` (`Id`, `Etag`) objects, as JSON.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub details: Vec<Value>,
}

/// Port of `OperationExceptionResult`: the error of a faulted operation.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OperationExceptionResult {
    /// Port of `Type`: the server's .NET exception type.
    #[serde(rename = "Type", default)]
    pub type_name: Option<String>,
    /// Port of `Message`.
    #[serde(default)]
    pub message: Option<String>,
    /// Port of `Error`: the full error text, with the server's stack trace.
    #[serde(default)]
    pub error: Option<String>,
    /// Port of `StatusCode`: the HTTP status the error maps to (409 for conflicts, …).
    #[serde(default)]
    pub status_code: u16,
}

/// Port of `OperationMultipleExceptionsResult`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OperationMultipleExceptionsResult {
    /// Port of `Message`.
    #[serde(default)]
    pub message: Option<String>,
    /// Port of `Exceptions`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub exceptions: Vec<OperationExceptionResult>,
}

/// Port of `IOperationProgress`: how far a running operation got.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum OperationProgress {
    /// `DeterminateProgress`.
    Determinate(DeterminateProgress),
    /// `IndeterminateProgressCount`.
    IndeterminateCount(IndeterminateProgressCount),
    /// `IndeterminateProgress`.
    Indeterminate(IndeterminateProgress),
    /// `BulkInsertProgress`.
    BulkInsert(BulkInsertProgress),
    /// `SmugglerResult.SmugglerProgress`: a running export or import.
    Smuggler(Box<SmugglerProgress>),
    /// `ShardedSmugglerProgress`.
    ShardedSmuggler(Box<ShardedSmugglerProgress>),
    /// `OfflineMigrationProgress`.
    OfflineMigration(Box<OfflineMigrationProgress>),
    /// Any other progress, as the server sent it (with its `$type`).
    Other(Value),
}

impl OperationProgress {
    fn from_value(value: Value) -> Self {
        let progress = match dotnet_type(&value) {
            Some("Raven.Client.Documents.Operations.DeterminateProgress") => {
                typed::<DeterminateProgress>(value).map(OperationProgress::Determinate)
            }
            Some("Raven.Client.Documents.Operations.IndeterminateProgressCount") => {
                typed::<IndeterminateProgressCount>(value)
                    .map(OperationProgress::IndeterminateCount)
            }
            Some("Raven.Client.Documents.Operations.IndeterminateProgress") => {
                typed::<IndeterminateProgress>(value).map(OperationProgress::Indeterminate)
            }
            Some("Raven.Client.Documents.Operations.BulkInsertProgress") => {
                typed::<BulkInsertProgress>(value).map(OperationProgress::BulkInsert)
            }
            Some("Raven.Client.Documents.Smuggler.SmugglerResult+SmugglerProgress") => {
                typed::<SmugglerProgress>(value).map(|p| OperationProgress::Smuggler(Box::new(p)))
            }
            Some("Raven.Client.Documents.Smuggler.ShardedSmugglerProgress") => {
                typed::<ShardedSmugglerProgress>(value)
                    .map(|p| OperationProgress::ShardedSmuggler(Box::new(p)))
            }
            Some("Raven.Client.Documents.Smuggler.OfflineMigrationProgress") => {
                typed::<OfflineMigrationProgress>(value)
                    .map(|p| OperationProgress::OfflineMigration(Box::new(p)))
            }
            _ => Err(value),
        };
        progress.unwrap_or_else(OperationProgress::Other)
    }
}

impl<'de> Deserialize<'de> for OperationProgress {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        Value::deserialize(deserializer).map(OperationProgress::from_value)
    }
}

/// Port of `DeterminateProgress`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DeterminateProgress {
    /// Port of `Processed`.
    #[serde(default)]
    pub processed: i64,
    /// Port of `Total`.
    #[serde(default)]
    pub total: i64,
}

/// Port of `IndeterminateProgressCount`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndeterminateProgressCount {
    /// Port of `Processed`.
    #[serde(default)]
    pub processed: i64,
}

/// Port of `IndeterminateProgress`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndeterminateProgress {
    /// Port of `Progress`: a description.
    #[serde(default)]
    pub progress: Option<String>,
}

/// Port of `BulkInsertProgress`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct BulkInsertProgress {
    /// Port of `Total`.
    #[serde(default)]
    pub total: i64,
    /// Port of `BatchCount`.
    #[serde(default)]
    pub batch_count: i64,
    /// Port of `LastProcessedId`.
    #[serde(default)]
    pub last_processed_id: Option<String>,
    /// Port of `DocumentsProcessed`.
    #[serde(default)]
    pub documents_processed: i64,
    /// Port of `AttachmentsProcessed`.
    #[serde(default)]
    pub attachments_processed: i64,
    /// Port of `CountersProcessed`.
    #[serde(default)]
    pub counters_processed: i64,
    /// Port of `TimeSeriesProcessed`.
    #[serde(default)]
    pub time_series_processed: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_captured_states() {
        let state: OperationState = serde_json::from_str(include_str!(
            "../../../tests/fixtures/commands/responses/operation_state_completed.json"
        ))
        .unwrap();
        assert_eq!(state.status, OperationStatus::Completed);
        assert_eq!(state.progress, None);
        let bulk = state
            .result
            .as_ref()
            .and_then(OperationResult::as_bulk)
            .unwrap();
        assert_eq!(bulk.total, 1);
        assert_eq!(state.result.unwrap().message(), Some("Processed 1 items."));

        let state: OperationState = serde_json::from_str(include_str!(
            "../../../tests/fixtures/commands/responses/operation_state_faulted.json"
        ))
        .unwrap();
        assert_eq!(state.status, OperationStatus::Faulted);
        let Some(OperationResult::Exception(error)) = state.result else {
            panic!("expected an exception result");
        };
        assert_eq!(
            error.type_name.as_deref(),
            Some("Raven.Client.Exceptions.Documents.Patching.JavaScriptException")
        );
        assert_eq!(error.status_code, 500);

        let state: OperationState = serde_json::from_str(include_str!(
            "../../../tests/fixtures/commands/responses/server_operation_state_completed.json"
        ))
        .unwrap();
        let Some(OperationResult::Other(result)) = state.result else {
            panic!("expected an unmodeled result");
        };
        assert_eq!(result["Name"], "fixtures");
    }

    #[test]
    fn reads_progress_types() {
        let state: OperationState = serde_json::from_str(
            r#"{"Status":"InProgress","Result":null,"Progress":{"$type":"Raven.Client.Documents.Operations.DeterminateProgress, Raven.Client","Processed":5,"Total":10}}"#,
        )
        .unwrap();
        assert_eq!(state.status, OperationStatus::InProgress);
        assert!(matches!(
            state.progress,
            Some(OperationProgress::Determinate(DeterminateProgress {
                processed: 5,
                total: 10
            }))
        ));
        let progress: OperationProgress = serde_json::from_str(
            r#"{"$type":"Raven.Client.Documents.Operations.IndeterminateProgressCount, Raven.Client","Processed":3}"#,
        )
        .unwrap();
        assert!(matches!(progress, OperationProgress::IndeterminateCount(_)));
        let progress: OperationProgress =
            serde_json::from_str(r#"{"$type":"Some.Future.Progress, Raven.Client"}"#).unwrap();
        assert!(matches!(progress, OperationProgress::Other(_)));
        let status: OperationStatus = serde_json::from_str("\"Paused\"").unwrap();
        assert_eq!(status, OperationStatus::Unknown("Paused".to_owned()));
    }
}
