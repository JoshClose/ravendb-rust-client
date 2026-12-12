//! Port of `Raven.Client/Documents/Operations/Counters/CountersDetail.cs` (`CountersDetail`,
//! `CounterDetail`).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Port of `CountersDetail`: the counters returned by [`GetCountersOperation`] and
/// [`CounterBatchOperation`].
///
/// [`GetCountersOperation`]: super::GetCountersOperation
/// [`CounterBatchOperation`]: super::CounterBatchOperation
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CountersDetail {
    /// Port of `Counters`, in the order they were asked for. A counter that doesn't exist is
    /// `None`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub counters: Vec<Option<CounterDetail>>,
}

/// Port of `CounterDetail`: one counter of a document.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CounterDetail {
    /// Port of `DocumentId`.
    #[serde(default)]
    pub document_id: Option<String>,
    /// Port of `CounterName`.
    #[serde(default)]
    pub counter_name: Option<String>,
    /// Port of `TotalValue`: the sum of the values on all nodes.
    #[serde(default)]
    pub total_value: i64,
    /// Port of `Etag`.
    #[serde(default)]
    pub etag: i64,
    /// Port of `CounterValues`: the value on each node (by database id), when asked for with
    /// `return_full_results` or
    /// [`reply_with_all_nodes_values`](super::CounterBatch::reply_with_all_nodes_values).
    #[serde(default)]
    pub counter_values: Option<HashMap<String, i64>>,
    /// Port of `ChangeVector`.
    #[serde(default)]
    pub change_vector: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_server_responses() {
        let detail: CountersDetail = serde_json::from_str(
            r#"{"Counters":[{"DocumentId":"users/1","CounterName":"likes","TotalValue":15,"CounterValues":{"A:1-x":10,"B:2-y":5},"Etag":3,"ChangeVector":null,"Other":1},null]}"#,
        )
        .unwrap();
        let likes = detail.counters[0].as_ref().unwrap();
        assert_eq!(likes.counter_name.as_deref(), Some("likes"));
        assert_eq!(likes.total_value, 15);
        assert_eq!(likes.counter_values.as_ref().unwrap()["B:2-y"], 5);
        assert!(detail.counters[1].is_none());
        let empty: CountersDetail = serde_json::from_str(r#"{"Counters":null}"#).unwrap();
        assert!(empty.counters.is_empty());
    }
}
