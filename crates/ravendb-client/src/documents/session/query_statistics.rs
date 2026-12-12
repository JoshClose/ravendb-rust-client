//! Ports of `QueryStatistics.cs` and `Ordering.cs` (`OrderingType`, `NullsOrdering`,
//! `OrderingUtil`).

use crate::documents::indexes::RangeType;
use crate::documents::queries::QueryResult;
use chrono::{DateTime, Utc};

/// Port of `QueryStatistics`: what the server reported about a query (staleness, total
/// results, duration, …).
///
/// Pass one to [`DocumentQuery::statistics`](super::DocumentQuery::statistics); it is filled
/// in when the query runs, as C#'s `out QueryStatistics` is:
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # use ravendb_client::documents::session::QueryStatistics;
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let mut stats = QueryStatistics::default();
/// let users = session
///     .query::<serde_json::Value>()
///     .statistics(&mut stats)
///     .to_list()
///     .await?;
/// println!("{} of {} results", users.len(), stats.total_results);
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct QueryStatistics {
    /// Port of `IsStale`: the index hadn't caught up with every document.
    pub is_stale: bool,
    /// Port of `DurationInMs`: `-1` when the result came from the HTTP cache.
    pub duration_in_ms: i64,
    /// Port of `TotalResults`.
    pub total_results: i64,
    /// Port of `SkippedResults`.
    pub skipped_results: i64,
    /// Port of `ScannedResults`.
    pub scanned_results: Option<i64>,
    /// Port of `Timestamp` (the index timestamp, as C# sets it).
    pub timestamp: Option<DateTime<Utc>>,
    /// Port of `IndexName`.
    pub index_name: Option<String>,
    /// Port of `IndexTimestamp`.
    pub index_timestamp: Option<DateTime<Utc>>,
    /// Port of `LastQueryTime`.
    pub last_query_time: Option<DateTime<Utc>>,
    /// Port of `ResultEtag`.
    pub result_etag: Option<i64>,
    /// Port of `NodeTag`: the node that ran the query.
    pub node_tag: Option<String>,
}

impl QueryStatistics {
    /// Port of `UpdateQueryStats`.
    pub(crate) fn update_query_stats(&mut self, result: &QueryResult) {
        self.is_stale = result.is_stale;
        self.duration_in_ms = result.duration_in_ms;
        self.total_results = result.total_results;
        self.skipped_results = result.skipped_results;
        self.scanned_results = result.scanned_results;
        self.timestamp = result.index_timestamp;
        self.index_name.clone_from(&result.index_name);
        self.index_timestamp = result.index_timestamp;
        self.last_query_time = result.last_query_time;
        self.result_etag = Some(result.result_etag);
        self.node_tag.clone_from(&result.node_tag);
    }
}

impl From<&QueryResult> for QueryStatistics {
    fn from(result: &QueryResult) -> Self {
        let mut stats = Self::default();
        stats.update_query_stats(result);
        stats
    }
}

/// Port of `OrderingType`: how `order by` compares values.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum OrderingType {
    /// `String`: lexical order (the default).
    #[default]
    String,
    /// `Long`: as integers (` as long`).
    Long,
    /// `Double`: as numbers (` as double`).
    Double,
    /// `AlphaNumeric`: numbers inside strings compare as numbers (` as alphaNumeric`).
    AlphaNumeric,
}

/// Port of `NullsOrdering` (RavenDB 7.2): where an ordering puts the documents that have no
/// value in the field, with [`DocumentQuery::nulls`](super::DocumentQuery::nulls).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[non_exhaustive]
pub enum NullsOrdering {
    /// `Default`: where the server puts them (nothing is written).
    #[default]
    Default,
    /// `First`: before the other results (` nulls first`).
    First,
    /// `Last`: after the other results (` nulls last`).
    Last,
}

impl OrderingType {
    /// Port of `OrderingUtil.GetOrderingFromRangeType`.
    pub fn from_range_type(range_type: &RangeType) -> Self {
        match range_type {
            RangeType::Double => OrderingType::Double,
            RangeType::Long => OrderingType::Long,
            _ => OrderingType::String,
        }
    }
}
