//! Port of `Raven.Client/Documents/Indexes/IndexStats.cs`.

use super::{
    IndexFailureInformation, IndexLockMode, IndexPriority, IndexRunningStatus, IndexSourceType,
    IndexState, IndexType, IndexingPerformanceBasicStats, SearchEngineType,
};
use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::util::Size;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::collections::HashMap;

/// Port of `IndexStats`: the statistics of one index, from
/// [`GetIndexStatisticsOperation`](crate::documents::operations::indexes::GetIndexStatisticsOperation).
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexStats {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `MapAttempts`.
    #[serde(default)]
    pub map_attempts: i32,
    /// Port of `MapSuccesses`.
    #[serde(default)]
    pub map_successes: i32,
    /// Port of `MapErrors`.
    #[serde(default)]
    pub map_errors: i32,
    /// Port of `MapReferenceAttempts`.
    #[serde(default)]
    pub map_reference_attempts: Option<i32>,
    /// Port of `MapReferenceSuccesses`.
    #[serde(default)]
    pub map_reference_successes: Option<i32>,
    /// Port of `MapReferenceErrors`.
    #[serde(default)]
    pub map_reference_errors: Option<i32>,
    /// Port of `ReduceAttempts`.
    #[serde(default)]
    pub reduce_attempts: Option<i64>,
    /// Port of `ReduceSuccesses`.
    #[serde(default)]
    pub reduce_successes: Option<i64>,
    /// Port of `ReduceErrors`.
    #[serde(default)]
    pub reduce_errors: Option<i64>,
    /// Port of `ReduceOutputCollection`.
    #[serde(default)]
    pub reduce_output_collection: Option<String>,
    /// Port of `ReduceOutputReferencePattern`.
    #[serde(default)]
    pub reduce_output_reference_pattern: Option<String>,
    /// Port of `PatternReferencesCollectionName`.
    #[serde(default)]
    pub pattern_references_collection_name: Option<String>,
    /// Port of `MappedPerSecondRate`.
    #[serde(default)]
    pub mapped_per_second_rate: f64,
    /// Port of `ReducedPerSecondRate`.
    #[serde(default)]
    pub reduced_per_second_rate: f64,
    /// Port of `MaxNumberOfOutputsPerDocument`.
    #[serde(default)]
    pub max_number_of_outputs_per_document: i32,
    /// Port of `Collections`: indexing progress per collection.
    #[serde(default)]
    pub collections: Option<HashMap<String, CollectionStats>>,
    /// Port of `LastQueryingTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_querying_time: Option<DateTime<Utc>>,
    /// Port of `State`.
    #[serde(default)]
    pub state: IndexState,
    /// Port of `Priority`.
    #[serde(default)]
    pub priority: IndexPriority,
    /// Port of `CreatedTimestamp`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub created_timestamp: Option<DateTime<Utc>>,
    /// Port of `LastIndexingTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_indexing_time: Option<DateTime<Utc>>,
    /// Port of `IsStale`.
    #[serde(default)]
    pub is_stale: bool,
    /// Port of `LockMode`.
    #[serde(default)]
    pub lock_mode: IndexLockMode,
    /// Port of `Type`.
    #[serde(default, rename = "Type")]
    pub index_type: IndexType,
    /// Port of `SearchEngineType`.
    #[serde(default)]
    pub search_engine_type: SearchEngineType,
    /// Port of `ArchivedDataProcessingBehavior`.
    #[serde(default)]
    pub archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
    /// Port of `Status`.
    #[serde(default)]
    pub status: IndexRunningStatus,
    /// Port of `EntriesCount`.
    #[serde(default)]
    pub entries_count: i64,
    /// Port of `ErrorsCount`.
    #[serde(default)]
    pub errors_count: i32,
    /// Port of `SourceType`.
    #[serde(default)]
    pub source_type: IndexSourceType,
    /// Port of `ReferencedCollections`.
    #[serde(default)]
    pub referenced_collections: Option<Vec<String>>,
    /// Port of `Memory`.
    #[serde(default)]
    pub memory: Option<MemoryStats>,
    /// Port of `LastBatchStats`.
    #[serde(default)]
    pub last_batch_stats: Option<IndexingPerformanceBasicStats>,
}

impl IndexStats {
    /// Port of `IsInvalidIndex`: more than 15% of the index's attempts failed (see
    /// [`IndexFailureInformation::check_index_invalid`]).
    pub fn is_invalid_index(&self) -> bool {
        IndexFailureInformation::check_index_invalid(
            self.map_attempts.into(),
            self.map_errors.into(),
            self.map_reference_attempts.map(Into::into),
            self.map_reference_errors.map(Into::into),
            self.reduce_attempts,
            self.reduce_errors,
            self.is_stale,
        )
    }
}

/// Port of `IndexStats.MemoryStats`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct MemoryStats {
    /// Port of `DiskSize`.
    #[serde(default)]
    pub disk_size: Option<Size>,
    /// Port of `ThreadAllocations`.
    #[serde(default)]
    pub thread_allocations: Option<Size>,
    /// Port of `MemoryBudget`.
    #[serde(default)]
    pub memory_budget: Option<Size>,
}

/// Port of `IndexStats.CollectionStats`: how far an index got in one collection.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CollectionStats {
    /// Port of `LastProcessedDocumentEtag`.
    pub last_processed_document_etag: i64,
    /// Port of `LastProcessedTombstoneEtag`.
    pub last_processed_tombstone_etag: i64,
    /// Port of `LastProcessedTimeSeriesDeletedRangeEtag`.
    pub last_processed_time_series_deleted_range_etag: i64,
    /// Port of `DocumentLag`: documents left to index, or -1 if unknown.
    pub document_lag: i64,
    /// Port of `TombstoneLag`: tombstones left to process, or -1 if unknown.
    pub tombstone_lag: i64,
}

impl Default for CollectionStats {
    fn default() -> Self {
        Self {
            last_processed_document_etag: 0,
            last_processed_tombstone_etag: 0,
            last_processed_time_series_deleted_range_etag: 0,
            document_lag: -1,
            tombstone_lag: -1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::Value;

    #[test]
    fn reads_the_csharp_defaults() {
        let others: Value =
            serde_json::from_str(include_str!("../../../tests/fixtures/indexes/others.json"))
                .unwrap();
        let stats: IndexStats =
            serde_json::from_str(others["index_stats"].as_str().unwrap()).unwrap();
        assert_eq!(stats.name.as_deref(), Some("Users/ByName"));
        assert_eq!(
            stats.collections.as_ref().unwrap()["Users"].document_lag,
            -1
        );
        assert_eq!(stats.priority, IndexPriority::Low);
        assert_eq!(stats.index_type, IndexType::None);
        assert!(!stats.is_invalid_index());
        assert_eq!(stats.memory.unwrap().disk_size.unwrap().size_in_bytes, 0);
    }

    #[test]
    fn reads_server_statistics() {
        let response: Value = serde_json::from_str(include_str!(
            "../../../tests/fixtures/indexes/responses/get_index_statistics.json"
        ))
        .unwrap();
        let stats: IndexStats = serde_json::from_value(response["Results"][0].clone()).unwrap();
        assert_eq!(stats.index_type, IndexType::MapReduce);
        assert_eq!(stats.search_engine_type, SearchEngineType::Corax);
        assert_eq!(stats.reduce_attempts, Some(2));
        assert_eq!(stats.source_type, IndexSourceType::Documents);
        assert!(stats.created_timestamp.is_some());
    }
}
