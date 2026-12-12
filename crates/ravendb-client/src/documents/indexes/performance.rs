//! Port of the indexing performance types of `Raven.Client.Documents.Indexes`:
//! `IndexPerformanceStats.cs`, `IndexingPerformanceStats.cs` (with
//! `IndexingPerformanceBasicStats`), `IndexingPerformanceOperation.cs`,
//! `ReduceRunDetails.cs` (with `TreesReduceDetails`, `MapRunDetails`, `ReferenceRunDetails`
//! and `CleanupRunDetails`), `LuceneMergeDetails.cs` and `StorageCommitDetails.cs`.

use crate::http::server_node::null_as_default;
use crate::util::Size;
use chrono::{DateTime, Utc};
use serde::Deserialize;

/// Port of `IndexPerformanceStats`: the recent indexing batches of one index, from
/// [`GetIndexPerformanceStatisticsOperation`](crate::documents::operations::indexes::GetIndexPerformanceStatisticsOperation).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexPerformanceStats {
    /// Port of `Name`: the index name.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `Performance`: one entry per batch.
    #[serde(default, deserialize_with = "null_as_default")]
    pub performance: Vec<IndexingPerformanceStats>,
}

/// Port of `IndexingPerformanceBasicStats`: the counters of one indexing batch.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexingPerformanceBasicStats {
    /// Port of `InputCount`.
    #[serde(default)]
    pub input_count: i64,
    /// Port of `FailedCount`.
    #[serde(default)]
    pub failed_count: i64,
    /// Port of `OutputCount`.
    #[serde(default)]
    pub output_count: i64,
    /// Port of `SuccessCount`.
    #[serde(default)]
    pub success_count: i64,
    /// Port of `Started`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub started: Option<DateTime<Utc>>,
    /// Port of `DurationInMs`.
    #[serde(default)]
    pub duration_in_ms: f64,
    /// Port of `AllocatedManagedBytes`.
    #[serde(default)]
    pub allocated_managed_bytes: Option<Size>,
    /// Port of `AllocatedUnmanagedBytes`.
    #[serde(default)]
    pub allocated_unmanaged_bytes: Option<Size>,
    /// Port of `DocumentsSize`.
    #[serde(default)]
    pub documents_size: Option<Size>,
    /// Port of `TombstoneDeleteSuccesses`.
    #[serde(default)]
    pub tombstone_delete_successes: i64,
}

/// Port of `IndexingPerformanceStats`: one indexing batch, with its breakdown.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexingPerformanceStats {
    /// Port of `Id`.
    #[serde(default)]
    pub id: i32,
    /// Port of `Completed`: unset while the batch runs.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub completed: Option<DateTime<Utc>>,
    /// Port of `Details`.
    #[serde(default)]
    pub details: Option<IndexingPerformanceOperation>,
    /// The counters inherited from `IndexingPerformanceBasicStats`.
    #[serde(flatten)]
    pub stats: IndexingPerformanceBasicStats,
}

/// Port of `IndexingPerformanceOperation`: one step of an indexing batch, with its
/// sub-steps.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexingPerformanceOperation {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `DurationInMs`.
    #[serde(default)]
    pub duration_in_ms: f64,
    /// Port of `ReduceDetails`.
    #[serde(default)]
    pub reduce_details: Option<ReduceRunDetails>,
    /// Port of `MapDetails`.
    #[serde(default)]
    pub map_details: Option<MapRunDetails>,
    /// Port of `CleanupDetails`.
    #[serde(default)]
    pub cleanup_details: Option<CleanupRunDetails>,
    /// Port of `LuceneMergeDetails`.
    #[serde(default)]
    pub lucene_merge_details: Option<LuceneMergeDetails>,
    /// Port of `CommitDetails`.
    #[serde(default)]
    pub commit_details: Option<StorageCommitDetails>,
    /// Port of `Operations`: the sub-steps.
    #[serde(default, deserialize_with = "null_as_default")]
    pub operations: Vec<IndexingPerformanceOperation>,
    /// Port of `ReferenceDetails`.
    #[serde(default)]
    pub reference_details: Option<ReferenceRunDetails>,
}

/// Port of `ReduceRunDetails`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ReduceRunDetails {
    /// Port of `ProcessPrivateMemory`.
    pub process_private_memory: i64,
    /// Port of `ProcessWorkingSet`.
    pub process_working_set: i64,
    /// Port of `CurrentlyAllocated`.
    pub currently_allocated: i64,
    /// Port of `ReduceAttempts`.
    pub reduce_attempts: i64,
    /// Port of `ReduceSuccesses`.
    pub reduce_successes: i64,
    /// Port of `ReduceErrors`.
    pub reduce_errors: i64,
    /// Port of `TreesReduceDetails`.
    pub trees_reduce_details: Option<TreesReduceDetails>,
}

/// Port of `TreesReduceDetails`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct TreesReduceDetails {
    /// Port of `NumberOfModifiedLeafs`.
    pub number_of_modified_leafs: i32,
    /// Port of `NumberOfModifiedBranches`.
    pub number_of_modified_branches: i32,
    /// Port of `NumberOfCompressedLeafs`.
    pub number_of_compressed_leafs: i32,
}

/// Port of `MapRunDetails`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct MapRunDetails {
    /// Port of `BatchCompleteReason`.
    pub batch_complete_reason: Option<String>,
    /// Port of `ProcessPrivateMemory`.
    pub process_private_memory: i64,
    /// Port of `ProcessWorkingSet`.
    pub process_working_set: i64,
    /// Port of `CurrentlyAllocated`.
    pub currently_allocated: i64,
    /// Port of `AllocationBudget`.
    pub allocation_budget: i64,
}

/// Port of `ReferenceRunDetails`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct ReferenceRunDetails {
    /// Port of `ReferenceAttempts`.
    pub reference_attempts: i32,
    /// Port of `ReferenceSuccesses`.
    pub reference_successes: i32,
    /// Port of `ReferenceErrors`.
    pub reference_errors: i32,
    /// Port of `ProcessPrivateMemory`.
    pub process_private_memory: i64,
    /// Port of `ProcessWorkingSet`.
    pub process_working_set: i64,
    /// Port of `CurrentlyAllocated`.
    pub currently_allocated: i64,
    /// Port of `AllocationBudget`.
    pub allocation_budget: i64,
    /// Port of `BatchCompleteReason`.
    pub batch_complete_reason: Option<String>,
}

/// Port of `CleanupRunDetails`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CleanupRunDetails {
    /// Port of `DeleteSuccesses`.
    pub delete_successes: i32,
    /// Port of `BatchCompleteReason`.
    pub batch_complete_reason: Option<String>,
}

/// Port of `LuceneMergeDetails`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct LuceneMergeDetails {
    /// Port of `TotalMergesCount`.
    pub total_merges_count: i32,
    /// Port of `ExecutedMergesCount`.
    pub executed_merges_count: i32,
    /// Port of `MergedFilesCount`.
    pub merged_files_count: i64,
    /// Port of `MergedDocumentsCount`.
    pub merged_documents_count: i64,
}

/// Port of `StorageCommitDetails`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct StorageCommitDetails {
    /// Port of `NumberOfModifiedPages`.
    pub number_of_modified_pages: i32,
    /// Port of `NumberOf4KbsWrittenToDisk`.
    #[serde(rename = "NumberOf4KbsWrittenToDisk")]
    pub number_of_4kbs_written_to_disk: i32,
}
