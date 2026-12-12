//! Port of `Raven.Client/Documents/Replication/ReplicationPerformance.cs`,
//! `IncomingReplicationPerformanceStats.cs`, `OutgoingReplicationPerformanceStats.cs` (with
//! `ReplicationPerformanceBase`), `ReplicationPerformanceOperation.cs` and
//! `ReplicationError.cs`: what `GET /replication/performance` returns.
//!
//! C#'s abstract `ReplicationPerformanceBase` becomes fields repeated in
//! [`IncomingReplicationPerformanceStats`] and [`OutgoingReplicationPerformanceStats`]; the
//! nested `NetworkStats` and `StorageStats` classes are [`IncomingNetworkStats`],
//! [`OutgoingNetworkStats`] and [`OutgoingStorageStats`].

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Port of `ReplicationPerformance`: recent replication batches, per destination and source.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ReplicationPerformance {
    /// Port of `Outgoing`: batches sent, per destination.
    #[serde(default)]
    pub outgoing: Option<Vec<OutgoingStats>>,
    /// Port of `Incoming`: batches received, per source.
    #[serde(default)]
    pub incoming: Option<Vec<IncomingStats>>,
}

/// Port of `ReplicationPerformance.OutgoingStats`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OutgoingStats {
    /// Port of `Destination`.
    #[serde(default)]
    pub destination: Option<String>,
    /// Port of `Performance`.
    #[serde(default)]
    pub performance: Option<Vec<OutgoingReplicationPerformanceStats>>,
}

/// Port of `ReplicationPerformance.IncomingStats`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IncomingStats {
    /// Port of `Source`.
    #[serde(default)]
    pub source: Option<String>,
    /// Port of `Performance`.
    #[serde(default)]
    pub performance: Option<Vec<IncomingReplicationPerformanceStats>>,
}

/// Port of `IncomingReplicationPerformanceStats`: one received batch.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IncomingReplicationPerformanceStats {
    /// Port of `ReplicationPerformanceBase.Id`.
    #[serde(default)]
    pub id: i32,
    /// Port of `ReplicationPerformanceBase.Started`.
    #[serde(default, with = "crate::serde::date_time")]
    pub started: DateTime<Utc>,
    /// Port of `ReplicationPerformanceBase.DurationInMs`.
    #[serde(default)]
    pub duration_in_ms: f64,
    /// Port of `ReplicationPerformanceBase.Completed`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub completed: Option<DateTime<Utc>>,
    /// Port of `ReplicationPerformanceBase.BatchSizeInBytes`.
    #[serde(default)]
    pub batch_size_in_bytes: Option<i64>,
    /// Port of `ReplicationPerformanceBase.Details`.
    #[serde(default)]
    pub details: Option<ReplicationPerformanceOperation>,
    /// Port of `ReplicationPerformanceBase.Errors`.
    #[serde(default)]
    pub errors: Option<Vec<ReplicationError>>,
    /// Port of `ReceivedLastEtag`.
    #[serde(default)]
    pub received_last_etag: i64,
    /// Port of `DatabaseChangeVector`.
    #[serde(default)]
    pub database_change_vector: Option<String>,
    /// Port of `Network`.
    #[serde(default)]
    pub network: Option<IncomingNetworkStats>,
}

/// Port of `IncomingReplicationPerformanceStats.NetworkStats`: what a received batch held.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct IncomingNetworkStats {
    /// Port of `InputCount`.
    pub input_count: i32,
    /// Port of `DocumentReadCount`.
    pub document_read_count: i32,
    /// Port of `DocumentReadSizeInBytes`.
    pub document_read_size_in_bytes: i64,
    /// Port of `DocumentTombstoneReadCount`.
    pub document_tombstone_read_count: i32,
    /// Port of `DocumentTombstoneReadSizeInBytes`.
    pub document_tombstone_read_size_in_bytes: i64,
    /// Port of `RevisionReadCount`.
    pub revision_read_count: i32,
    /// Port of `RevisionReadSizeInBytes`.
    pub revision_read_size_in_bytes: i64,
    /// Port of `RevisionTombstoneReadCount`.
    pub revision_tombstone_read_count: i32,
    /// Port of `RevisionTombstoneReadSizeInBytes`.
    pub revision_tombstone_read_size_in_bytes: i64,
    /// Port of `AttachmentReadCount`.
    pub attachment_read_count: i32,
    /// Port of `AttachmentReadSizeInBytes`.
    pub attachment_read_size_in_bytes: i64,
    /// Port of `AttachmentStreamReadCount`.
    pub attachment_stream_read_count: i32,
    /// Port of `AttachmentStreamReadSizeInBytes`.
    pub attachment_stream_read_size_in_bytes: i64,
    /// Port of `AttachmentTombstoneReadCount`.
    pub attachment_tombstone_read_count: i32,
    /// Port of `AttachmentTombstoneReadSizeInBytes`.
    pub attachment_tombstone_read_size_in_bytes: i64,
    /// Port of `CounterReadCount`.
    pub counter_read_count: i32,
    /// Port of `CounterReadSizeInBytes`.
    pub counter_read_size_in_bytes: i64,
    /// Port of `TimeSeriesReadCount`.
    pub time_series_read_count: i32,
    /// Port of `TimeSeriesReadSizeInBytes`.
    pub time_series_read_size_in_bytes: i64,
    /// Port of `TimeSeriesDeletedRangeReadCount`.
    pub time_series_deleted_range_read_count: i32,
    /// Port of `TimeSeriesDeletedRangeReadSizeInBytes`.
    pub time_series_deleted_range_read_size_in_bytes: i64,
}

/// Port of `OutgoingReplicationPerformanceStats`: one sent batch.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct OutgoingReplicationPerformanceStats {
    /// Port of `ReplicationPerformanceBase.Id`.
    #[serde(default)]
    pub id: i32,
    /// Port of `ReplicationPerformanceBase.Started`.
    #[serde(default, with = "crate::serde::date_time")]
    pub started: DateTime<Utc>,
    /// Port of `ReplicationPerformanceBase.DurationInMs`.
    #[serde(default)]
    pub duration_in_ms: f64,
    /// Port of `ReplicationPerformanceBase.Completed`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub completed: Option<DateTime<Utc>>,
    /// Port of `ReplicationPerformanceBase.BatchSizeInBytes`.
    #[serde(default)]
    pub batch_size_in_bytes: Option<i64>,
    /// Port of `ReplicationPerformanceBase.Details`.
    #[serde(default)]
    pub details: Option<ReplicationPerformanceOperation>,
    /// Port of `ReplicationPerformanceBase.Errors`.
    #[serde(default)]
    pub errors: Option<Vec<ReplicationError>>,
    /// Port of `SendLastEtag`.
    #[serde(default)]
    pub send_last_etag: i64,
    /// Port of `LastAcceptedChangeVector`.
    #[serde(default)]
    pub last_accepted_change_vector: Option<String>,
    /// Port of `Storage`.
    #[serde(default)]
    pub storage: Option<OutgoingStorageStats>,
    /// Port of `Network`.
    #[serde(default)]
    pub network: Option<OutgoingNetworkStats>,
}

/// Port of `OutgoingReplicationPerformanceStats.NetworkStats`: what a sent batch held.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct OutgoingNetworkStats {
    /// Port of `AttachmentOutputCount`.
    pub attachment_output_count: i32,
    /// Port of `AttachmentOutputSizeInBytes`.
    pub attachment_output_size_in_bytes: i64,
    /// Port of `AttachmentStreamOutputCount`.
    pub attachment_stream_output_count: i32,
    /// Port of `AttachmentStreamOutputSizeInBytes`.
    pub attachment_stream_output_size_in_bytes: i64,
    /// Port of `AttachmentTombstoneOutputCount`.
    pub attachment_tombstone_output_count: i32,
    /// Port of `AttachmentTombstoneOutputSizeInBytes`.
    pub attachment_tombstone_output_size_in_bytes: i64,
    /// Port of `DocumentTombstoneOutputCount`.
    pub document_tombstone_output_count: i32,
    /// Port of `DocumentTombstoneOutputSizeInBytes`.
    pub document_tombstone_output_size_in_bytes: i64,
    /// Port of `DocumentOutputCount`.
    pub document_output_count: i32,
    /// Port of `DocumentOutputSizeInBytes`.
    pub document_output_size_in_bytes: i64,
    /// Port of `RevisionOutputCount`.
    pub revision_output_count: i32,
    /// Port of `RevisionOutputSizeInBytes`.
    pub revision_output_size_in_bytes: i64,
    /// Port of `RevisionTombstoneOutputCount`.
    pub revision_tombstone_output_count: i32,
    /// Port of `RevisionTombstoneOutputSizeInBytes`.
    pub revision_tombstone_output_size_in_bytes: i64,
    /// Port of `CounterOutputCount`.
    pub counter_output_count: i32,
    /// Port of `CounterOutputSizeInBytes`.
    pub counter_output_size_in_bytes: i64,
    /// Port of `TimeSeriesSegmentsOutputCount`.
    pub time_series_segments_output_count: i32,
    /// Port of `TimeSeriesSegmentsSizeInBytes`.
    pub time_series_segments_size_in_bytes: i64,
    /// Port of `TimeSeriesDeletedRangeOutputCount`.
    pub time_series_deleted_range_output_count: i32,
    /// Port of `TimeSeriesDeletedRangeOutputSizeInBytes`.
    pub time_series_deleted_range_output_size_in_bytes: i64,
}

/// Port of `OutgoingReplicationPerformanceStats.StorageStats`: what a sent batch read and
/// skipped.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct OutgoingStorageStats {
    /// Port of `InputCount`.
    pub input_count: i32,
    /// Port of `ArtificialDocumentSkipCount`.
    pub artificial_document_skip_count: i32,
    /// Port of `SystemDocumentSkipCount`.
    pub system_document_skip_count: i32,
    /// Port of `ChangeVectorSkipCount`.
    pub change_vector_skip_count: i32,
}

/// Port of `ReplicationPerformanceOperation`: a timed step of a batch, with its sub-steps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ReplicationPerformanceOperation {
    /// Port of `Name`.
    #[serde(default)]
    pub name: Option<String>,
    /// Port of `DurationInMs`. (C#'s property has no setter, so the C# client always reads
    /// 0; the value the server sent is kept here.)
    #[serde(default)]
    pub duration_in_ms: f64,
    /// Port of `Operations`.
    #[serde(default)]
    pub operations: Option<Vec<ReplicationPerformanceOperation>>,
}

/// Port of `ReplicationError`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct ReplicationError {
    /// Port of `Error`.
    #[serde(default)]
    pub error: Option<String>,
    /// Port of `Timestamp`.
    #[serde(default, with = "crate::serde::date_time")]
    pub timestamp: DateTime<Utc>,
}
