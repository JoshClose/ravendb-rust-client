//! Port of `Raven.Client.Documents.Queries.Timings`: where the server spent a query's time.

use serde::Deserialize;
use serde_json::Value;
use std::collections::BTreeMap;

/// Port of `QueryTimings`: the time a query took, broken down by stage.
///
/// Ask for it with [`DocumentQuery::timings`](crate::documents::session::DocumentQuery::timings).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct QueryTimings {
    /// Port of `DurationInMs`.
    pub duration_in_ms: i64,
    /// Port of `Timings`: the stages, by name.
    pub timings: Option<BTreeMap<String, QueryTimings>>,
    /// Port of `QueryPlan` (a `QueryInspectionNode` tree, Corax only).
    pub query_plan: Option<QueryInspectionNode>,
}

impl QueryTimings {
    /// Port of `Update`: takes the timings of a query result.
    pub(crate) fn update(&mut self, timings: Option<&QueryTimings>) {
        *self = timings.cloned().unwrap_or_default();
    }
}

/// Port of `QueryInspectionNode`: a node of a Corax query plan.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct QueryInspectionNode {
    /// Port of `Operation`.
    pub operation: Option<String>,
    /// Port of `Parameters`.
    pub parameters: Option<BTreeMap<String, Value>>,
    /// Port of `Children`.
    pub children: Option<Vec<QueryInspectionNode>>,
}
