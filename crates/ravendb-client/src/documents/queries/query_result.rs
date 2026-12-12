//! Port of `QueryResult`, `QueryResult<TResult, TIncludes>` and `QueryResultBase`.

use super::timings::QueryTimings;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::collections::HashMap;

/// Port of `QueryResult`: what the server returns for a query, with the results as raw
/// JSON documents.
///
/// The session turns the results into entities; this type is for the lower-level
/// [`QueryCommand`](crate::documents::commands::QueryCommand) and for
/// [`DocumentQuery::query_result`](crate::documents::session::DocumentQuery::query_result).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct QueryResult {
    /// Port of `Results`: the matching documents or projections.
    pub results: Vec<Value>,
    /// Port of `Includes`: included documents by id.
    pub includes: Map<String, Value>,
    /// Port of `CounterIncludes`.
    pub counter_includes: Option<Value>,
    /// Port of `RevisionIncludes`.
    pub revision_includes: Option<Value>,
    /// Port of `IncludedCounterNames`.
    pub included_counter_names: Option<HashMap<String, Vec<String>>>,
    /// Port of `TimeSeriesIncludes`.
    pub time_series_includes: Option<Value>,
    /// Port of `CompareExchangeValueIncludes`.
    pub compare_exchange_value_includes: Option<Value>,
    /// Port of `IncludedPaths`: the include paths the server applied.
    pub included_paths: Option<Vec<String>>,
    /// Port of `IsStale`: the index hadn't caught up with every document.
    pub is_stale: bool,
    /// Port of `IndexTimestamp`: when the index last indexed a document.
    #[serde(with = "crate::serde::date_time::option")]
    pub index_timestamp: Option<DateTime<Utc>>,
    /// Port of `IndexName`.
    pub index_name: Option<String>,
    /// Port of `ResultEtag`: changes when the results change.
    pub result_etag: i64,
    /// Port of `LastQueryTime`.
    #[serde(with = "crate::serde::date_time::option")]
    pub last_query_time: Option<DateTime<Utc>>,
    /// Port of `NodeTag`: the node that ran the query.
    pub node_tag: Option<String>,
    /// Port of `Timings`, when the query asked for them.
    pub timings: Option<QueryTimings>,
    /// Port of `TotalResults`.
    pub total_results: i64,
    /// Port of `CappedMaxResults`.
    pub capped_max_results: Option<i64>,
    /// Port of `SkippedResults`.
    pub skipped_results: i64,
    /// Port of `ScannedResults`.
    pub scanned_results: Option<i64>,
    /// Port of `Highlightings`: field → document key → fragments.
    pub highlightings: Option<HashMap<String, HashMap<String, Vec<String>>>>,
    /// Port of `Explanations`: document key → explanations.
    pub explanations: Option<HashMap<String, Vec<String>>>,
    /// Port of `DurationInMs`: `-1` when the result came from the HTTP cache.
    pub duration_in_ms: i64,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_a_server_result() {
        let result: QueryResult = serde_json::from_value(json!({
            "TotalResults": 2,
            "SkippedResults": 0,
            "CappedMaxResults": null,
            "DurationInMs": 3,
            "IncludedPaths": null,
            "IndexName": "Auto/Users/ByName",
            "Results": [{ "Name": "John", "@metadata": { "@id": "users/1" } }],
            "Includes": {},
            "IndexTimestamp": "2026-12-11T10:15:30.1234567Z",
            "LastQueryTime": "2026-12-11T10:15:31.0000000Z",
            "IsStale": false,
            "ResultEtag": -123456789,
            "NodeTag": "A",
            "Highlightings": { "Name": { "users/1": ["<b>John</b>"] } },
            "Timings": { "DurationInMs": 3, "Timings": { "Query": { "DurationInMs": 2, "Timings": null } } },
            "SomethingNew": 1
        }))
        .unwrap();
        assert_eq!(result.total_results, 2);
        assert_eq!(result.index_name.as_deref(), Some("Auto/Users/ByName"));
        assert_eq!(result.results.len(), 1);
        assert_eq!(result.result_etag, -123456789);
        assert!(result.index_timestamp.is_some());
        assert_eq!(
            result.highlightings.unwrap()["Name"]["users/1"],
            vec!["<b>John</b>".to_owned()]
        );
        let timings = result.timings.unwrap();
        assert_eq!(timings.duration_in_ms, 3);
        assert_eq!(timings.timings.unwrap()["Query"].duration_in_ms, 2);
    }
}
