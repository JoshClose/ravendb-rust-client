//! Port of `Raven.Client/Documents/Session/StreamQueryStatistics.cs`.

use chrono::{DateTime, Utc};
use serde::Deserialize;

/// Port of `StreamQueryStatistics`: what the server says about a streamed query before the
/// first result, from [`StreamResults::statistics`](super::StreamResults::statistics).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct StreamQueryStatistics {
    /// Port of `IndexName`: the index that answered the query.
    #[serde(default)]
    pub index_name: Option<String>,
    /// Port of `IsStale`: whether the index was stale (streams never wait for indexing).
    #[serde(default)]
    pub is_stale: bool,
    /// Port of `IndexTimestamp`: when the index was last updated.
    #[serde(default, with = "crate::serde::date_time")]
    pub index_timestamp: DateTime<Utc>,
    /// Port of `TotalResults`: how many results the query has.
    #[serde(default)]
    pub total_results: i32,
    /// Port of `ResultEtag`.
    #[serde(default)]
    pub result_etag: i64,
}
