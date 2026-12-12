//! Port of `Raven.Client/Documents/Operations/OperationState.cs` (`OperationState`,
//! `OperationStatus`, `IOperationResult`), `OperationExceptionResult.cs`,
//! `OperationMultipleExceptionsResult.cs`, `BulkOperationResult.cs` and
//! `IOperationProgress.cs`.
//!
//! C# deserializes results and progress to their .NET types through the `$type` property;
//! here they become [`OperationResult`] and [`OperationProgress`] variants. `Other` holds the
//! JSON of the rest, which the operations that produce them read with their own types
//! (compaction, revisions revert and adopt, transaction replay) or which have no client type.

use super::PatchStatus;
use super::backups::{BackupProgress, BackupResult, ShardedBackupProgress, ShardedBackupResult};
use super::schema_validation::{ValidateSchemaProgress, ValidateSchemaResult};
use crate::documents::smuggler::{
    OfflineMigrationProgress, OfflineMigrationResult, ShardedSmugglerProgress,
    ShardedSmugglerResult, SmugglerProgress, SmugglerResult,
};
use crate::server_wide::operations::{RestoreProgress, RestoreResult};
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
    /// `BackupResult`: a one-time backup ([`BackupOperation`](super::backups::BackupOperation)).
    Backup(Box<BackupResult>),
    /// `ShardedBackupResult`: a backup of a sharded database, per shard.
    ShardedBackup(Box<ShardedBackupResult>),
    /// `RestoreResult`: a restore
    /// ([`RestoreBackupOperation`](crate::server_wide::operations::RestoreBackupOperation)).
    Restore(Box<RestoreResult>),
    /// `ValidateSchemaResult` (RavenDB 7.2): a schema validation
    /// ([`StartSchemaValidationOperation`](super::schema_validation::StartSchemaValidationOperation)).
    ValidateSchema(Box<ValidateSchemaResult>),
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
            // The server leaves `SmugglerResult.Message` out of its JSON, and C#'s
            // `ShardedBackupResult.Message` is always null.
            OperationResult::Smuggler(_)
            | OperationResult::ShardedSmuggler(_)
            | OperationResult::OfflineMigration(_)
            | OperationResult::Backup(_)
            | OperationResult::ShardedBackup(_)
            | OperationResult::Restore(_)
            | OperationResult::ValidateSchema(_) => None,
        }
    }

    /// The bulk result, if this is one.
    pub fn as_bulk(&self) -> Option<&BulkOperationResult> {
        match self {
            OperationResult::Bulk(result) => Some(result),
            _ => None,
        }
    }

    /// The export or import result, if this is one, or the `SmugglerResult` part of an
    /// offline migration, backup or restore result (C#'s base class).
    pub fn as_smuggler(&self) -> Option<&SmugglerResult> {
        match self {
            OperationResult::Smuggler(result) => Some(result),
            OperationResult::OfflineMigration(result) => Some(&result.smuggler),
            OperationResult::Backup(result) => Some(&result.smuggler),
            OperationResult::Restore(result) => Some(&result.smuggler),
            _ => None,
        }
    }

    /// The backup result, if this is one.
    pub fn as_backup(&self) -> Option<&BackupResult> {
        match self {
            OperationResult::Backup(result) => Some(result),
            _ => None,
        }
    }

    /// The restore result, if this is one.
    pub fn as_restore(&self) -> Option<&RestoreResult> {
        match self {
            OperationResult::Restore(result) => Some(result),
            _ => None,
        }
    }

    /// The schema validation result, if this is one.
    pub fn as_validate_schema(&self) -> Option<&ValidateSchemaResult> {
        match self {
            OperationResult::ValidateSchema(result) => Some(result),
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
            Some(BackupResult::TYPE_NAME) => {
                typed::<BackupResult>(value).map(|r| OperationResult::Backup(Box::new(r)))
            }
            Some(ShardedBackupResult::TYPE_NAME) => typed::<ShardedBackupResult>(value)
                .map(|r| OperationResult::ShardedBackup(Box::new(r))),
            Some(RestoreResult::TYPE_NAME) => {
                typed::<RestoreResult>(value).map(|r| OperationResult::Restore(Box::new(r)))
            }
            Some(ValidateSchemaResult::TYPE_NAME) => typed::<ValidateSchemaResult>(value)
                .map(|r| OperationResult::ValidateSchema(Box::new(r))),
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
    /// Port of `Details`: what happened to each document, when the operation asked for
    /// details (`QueryOperationOptions::retrieve_details`).
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub details: Vec<BulkOperationDetails>,
}

/// Port of `IBulkOperationDetails`: one document's entry in [`BulkOperationResult::details`].
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub enum BulkOperationDetails {
    /// `BulkOperationResult.PatchDetails`: a patch by query.
    Patch(PatchDetails),
    /// `BulkOperationResult.DeleteDetails`: a delete by query.
    Delete(DeleteDetails),
    /// Details of another type, as the server sent them (with their `$type`).
    Other(Value),
}

impl<'de> Deserialize<'de> for BulkOperationDetails {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let value = Value::deserialize(deserializer)?;
        let details = match dotnet_type(&value) {
            Some("Raven.Client.Documents.Operations.BulkOperationResult+PatchDetails") => {
                typed::<PatchDetails>(value).map(BulkOperationDetails::Patch)
            }
            Some("Raven.Client.Documents.Operations.BulkOperationResult+DeleteDetails") => {
                typed::<DeleteDetails>(value).map(BulkOperationDetails::Delete)
            }
            _ => Err(value),
        };
        Ok(details.unwrap_or_else(BulkOperationDetails::Other))
    }
}

/// Port of `BulkOperationResult.PatchDetails`: what a patch by query did to one document.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct PatchDetails {
    /// Port of `Id`.
    pub id: String,
    /// Port of `ChangeVector`: the document's change vector after the patch.
    #[serde(default)]
    pub change_vector: Option<String>,
    /// Port of `Status`.
    pub status: PatchStatus,
}

/// Port of `BulkOperationResult.DeleteDetails`: one document a delete by query removed.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DeleteDetails {
    /// Port of `Id`.
    pub id: String,
    /// Port of `Etag`.
    #[serde(default)]
    pub etag: Option<i64>,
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
    /// `BackupProgress`: a running one-time backup.
    Backup(Box<BackupProgress>),
    /// `ShardedBackupProgress`: one shard of a running backup of a sharded database.
    ShardedBackup(Box<ShardedBackupProgress>),
    /// `RestoreProgress`: a running restore.
    Restore(Box<RestoreProgress>),
    /// `ValidateSchemaProgress` (RavenDB 7.2): a running schema validation.
    ValidateSchema(Box<ValidateSchemaProgress>),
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
            Some(BackupProgress::TYPE_NAME) => {
                typed::<BackupProgress>(value).map(|p| OperationProgress::Backup(Box::new(p)))
            }
            Some(ShardedBackupProgress::TYPE_NAME) => typed::<ShardedBackupProgress>(value)
                .map(|p| OperationProgress::ShardedBackup(Box::new(p))),
            Some(RestoreProgress::TYPE_NAME) => {
                typed::<RestoreProgress>(value).map(|p| OperationProgress::Restore(Box::new(p)))
            }
            Some(ValidateSchemaProgress::TYPE_NAME) => typed::<ValidateSchemaProgress>(value)
                .map(|p| OperationProgress::ValidateSchema(Box::new(p))),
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
    fn reads_bulk_operation_details() {
        // As a 6.2.24 server reports a patch by query with RetrieveDetails.
        let result: OperationResult = serde_json::from_str(
            r#"{"$type":"Raven.Client.Documents.Operations.BulkOperationResult, Raven.Client","Total":3,"Message":"Processed 3 items.","Details":[{"$type":"Raven.Client.Documents.Operations.BulkOperationResult+PatchDetails, Raven.Client","Id":"users/1","ChangeVector":"A:2-abc","Status":"Patched"},{"$type":"Raven.Client.Documents.Operations.BulkOperationResult+PatchDetails, Raven.Client","Id":"users/2","ChangeVector":null,"Status":"NotModified"},{"$type":"Raven.Client.Documents.Operations.BulkOperationResult+DeleteDetails, Raven.Client","Id":"users/3","Etag":7},{"$type":"Some.Future.Details, Raven.Client","Id":"users/4"}],"Query":"from Users","DocumentsProcessed":3,"AttachmentsProcessed":0,"CountersProcessed":0,"TimeSeriesProcessed":0}"#,
        )
        .unwrap();
        let bulk = result.as_bulk().unwrap();
        assert_eq!(bulk.details.len(), 4);
        let BulkOperationDetails::Patch(patch) = &bulk.details[0] else {
            panic!("{:?}", bulk.details[0]);
        };
        assert_eq!(patch.id, "users/1");
        assert_eq!(patch.change_vector.as_deref(), Some("A:2-abc"));
        assert_eq!(patch.status, PatchStatus::Patched);
        assert!(matches!(
            &bulk.details[1],
            BulkOperationDetails::Patch(PatchDetails {
                status: PatchStatus::NotModified,
                change_vector: None,
                ..
            })
        ));
        assert!(matches!(
            &bulk.details[2],
            BulkOperationDetails::Delete(DeleteDetails { id, etag: Some(7), .. }) if id == "users/3"
        ));
        assert!(matches!(&bulk.details[3], BulkOperationDetails::Other(v) if v["Id"] == "users/4"));
        // Without details the server sends an empty array (or null).
        let empty: BulkOperationResult =
            serde_json::from_str(r#"{"Total":1,"Details":null}"#).unwrap();
        assert!(empty.details.is_empty());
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
