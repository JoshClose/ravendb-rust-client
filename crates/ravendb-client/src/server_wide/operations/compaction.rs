//! Port of `Raven.Client/ServerWide/Operations/CompactionResult.cs`, `CompactionProgress.cs`
//! (with `CompactionProgressBase<T>`) and `IndexOptimizeResult.cs`: what a compaction (and an
//! index optimization) reports.
//!
//! The operation state reads them as
//! [`OperationResult::Other`] and [`OperationProgress::Other`]; convert with
//! [`CompactionResult::from_operation_result`], [`CompactionProgress::from_operation_progress`]
//! and [`IndexOptimizeResult::from_operation_result`]. The server-side message helpers
//! (`AddInfo`, `AddWarning`, `AddError`) aren't ported.

use crate::documents::operations::{OperationProgress, OperationResult};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

/// The .NET type name of a result or progress (`$type` without the assembly).
fn dotnet_type(value: &Value) -> Option<&str> {
    let full = value.get("$type")?.as_str()?;
    Some(full.split(',').next().unwrap_or(full).trim())
}

fn typed<T: serde::de::DeserializeOwned>(value: &Value, type_name: &str) -> Option<T> {
    if dotnet_type(value) != Some(type_name) {
        return None;
    }
    serde_json::from_value(value.clone()).ok()
}

/// Port of `CompactionResult`: the result of compacting a database (and its indexes).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CompactionResult {
    /// Port of `Message`: the last message.
    #[serde(default)]
    pub message: Option<String>,
    /// Port of `TreeName`: the storage tree being compacted.
    #[serde(default)]
    pub tree_name: Option<String>,
    /// Port of `TreeProgress`.
    #[serde(default)]
    pub tree_progress: i64,
    /// Port of `TreeTotal`.
    #[serde(default)]
    pub tree_total: i64,
    /// Port of `GlobalProgress`.
    #[serde(default)]
    pub global_progress: i64,
    /// Port of `GlobalTotal`.
    #[serde(default)]
    pub global_total: i64,
    /// Port of `Skipped`.
    #[serde(default)]
    pub skipped: bool,
    /// Port of `Processed`.
    #[serde(default)]
    pub processed: bool,
    /// Port of `IndexesResults`: the result of each compacted index (C# leaves it out when
    /// empty).
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub indexes_results: HashMap<String, CompactionResult>,
    /// Port of `Name`: the database or index name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `SizeBeforeCompactionInMb`.
    #[serde(default)]
    pub size_before_compaction_in_mb: i64,
    /// Port of `SizeAfterCompactionInMb`.
    #[serde(default)]
    pub size_after_compaction_in_mb: i64,
    /// Port of `Messages`: every message, oldest first.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub messages: Vec<String>,
}

impl CompactionResult {
    /// The compaction result in a finished operation's result, if it is one.
    pub fn from_operation_result(result: &OperationResult) -> Option<Self> {
        match result {
            OperationResult::Other(value) => {
                typed(value, "Raven.Client.ServerWide.Operations.CompactionResult")
            }
            _ => None,
        }
    }

    /// Port of `Progress`: the result seen as progress.
    pub fn progress(&self) -> CompactionProgress {
        CompactionProgress {
            message: self.message.clone(),
            tree_name: self.tree_name.clone(),
            tree_progress: self.tree_progress,
            tree_total: self.tree_total,
            global_progress: self.global_progress,
            global_total: self.global_total,
            skipped: self.skipped,
            processed: self.processed,
            indexes_results: self
                .indexes_results
                .iter()
                .map(|(name, result)| (name.clone(), result.progress()))
                .collect(),
        }
    }
}

/// Port of `CompactionProgress`: the progress of a running compaction.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CompactionProgress {
    /// Port of `Message`.
    #[serde(default)]
    pub message: Option<String>,
    /// Port of `TreeName`.
    #[serde(default)]
    pub tree_name: Option<String>,
    /// Port of `TreeProgress`.
    #[serde(default)]
    pub tree_progress: i64,
    /// Port of `TreeTotal`.
    #[serde(default)]
    pub tree_total: i64,
    /// Port of `GlobalProgress`.
    #[serde(default)]
    pub global_progress: i64,
    /// Port of `GlobalTotal`.
    #[serde(default)]
    pub global_total: i64,
    /// Port of `Skipped`.
    #[serde(default)]
    pub skipped: bool,
    /// Port of `Processed`.
    #[serde(default)]
    pub processed: bool,
    /// Port of `IndexesResults`: the progress of each index.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    pub indexes_results: HashMap<String, CompactionProgress>,
}

impl CompactionProgress {
    /// The compaction progress in an operation's progress, if it is one.
    pub fn from_operation_progress(progress: &OperationProgress) -> Option<Self> {
        match progress {
            OperationProgress::Other(value) => typed(
                value,
                "Raven.Client.ServerWide.Operations.CompactionProgress",
            ),
            _ => None,
        }
    }
}

/// Port of `IndexOptimizeResult`: the result of optimizing an index.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexOptimizeResult {
    /// Port of `IndexName`.
    #[serde(default)]
    pub index_name: Option<String>,
    /// Port of `Message`.
    #[serde(default)]
    pub message: Option<String>,
}

impl IndexOptimizeResult {
    /// The index optimize result in a finished operation's result, if it is one.
    pub fn from_operation_result(result: &OperationResult) -> Option<Self> {
        match result {
            OperationResult::Other(value) => typed(
                value,
                "Raven.Client.ServerWide.Operations.IndexOptimizeResult",
            ),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_compaction_results_from_the_operation_state() {
        let result: OperationResult = serde_json::from_str(
            r#"{"$type":"Raven.Client.ServerWide.Operations.CompactionResult, Raven.Client","Message":"done","TreeName":null,"TreeProgress":1,"TreeTotal":2,"GlobalProgress":3,"GlobalTotal":4,"Skipped":false,"Processed":true,"IndexesResults":{"Users":{"$type":"Raven.Client.ServerWide.Operations.CompactionResult, Raven.Client","Name":"Users","Processed":true}},"Name":"db","SizeBeforeCompactionInMb":10,"SizeAfterCompactionInMb":5,"Messages":["a","done"]}"#,
        )
        .unwrap();
        let compaction = CompactionResult::from_operation_result(&result).unwrap();
        assert_eq!(compaction.name.as_deref(), Some("db"));
        assert_eq!(compaction.size_before_compaction_in_mb, 10);
        assert_eq!(compaction.messages, ["a", "done"]);
        assert!(compaction.indexes_results["Users"].processed);
        let progress = compaction.progress();
        assert_eq!(progress.global_total, 4);
        assert!(progress.indexes_results["Users"].processed);
        assert!(IndexOptimizeResult::from_operation_result(&result).is_none());

        let progress: OperationProgress = serde_json::from_str(
            r#"{"$type":"Raven.Client.ServerWide.Operations.CompactionProgress, Raven.Client","Message":"m","TreeName":"t","TreeProgress":5,"TreeTotal":6,"GlobalProgress":7,"GlobalTotal":8,"Skipped":false,"Processed":false}"#,
        )
        .unwrap();
        let progress = CompactionProgress::from_operation_progress(&progress).unwrap();
        assert_eq!(progress.tree_total, 6);
        assert!(progress.indexes_results.is_empty());
    }

    #[test]
    fn reads_index_optimize_results() {
        let result: OperationResult = serde_json::from_str(
            r#"{"$type":"Raven.Client.ServerWide.Operations.IndexOptimizeResult, Raven.Client","IndexName":"Users","Message":null}"#,
        )
        .unwrap();
        let optimize = IndexOptimizeResult::from_operation_result(&result).unwrap();
        assert_eq!(optimize.index_name.as_deref(), Some("Users"));
    }
}
