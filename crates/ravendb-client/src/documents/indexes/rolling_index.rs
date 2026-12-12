//! Port of `Raven.Client/Documents/Indexes/RollingIndex.cs`.

use crate::http::server_node::null_as_default;
use crate::util::macros::server_enum;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Port of `RollingIndex`: the state of a rolling deployment of an index, from the database
/// record ([`DatabaseRecord::rolling_indexes`](crate::server_wide::DatabaseRecord::rolling_indexes)).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RollingIndex {
    /// Port of `ActiveDeployments`: the deployment on each node, by node tag.
    #[serde(default, deserialize_with = "null_as_default")]
    pub active_deployments: HashMap<String, RollingIndexDeployment>,
    /// Port of `RaftCommandIndex`.
    #[serde(default)]
    pub raft_command_index: i64,
}

/// Port of `RollingIndexDeployment`: the deployment of a rolling index on one node.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct RollingIndexDeployment {
    /// Port of `State`.
    #[serde(default)]
    pub state: RollingIndexState,
    /// Port of `CreatedAt`.
    #[serde(with = "crate::serde::date_time")]
    pub created_at: DateTime<Utc>,
    /// Port of `StartedAt`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub started_at: Option<DateTime<Utc>>,
    /// Port of `FinishedAt`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub finished_at: Option<DateTime<Utc>>,
}

server_enum! {
    /// Port of `RollingIndexState`.
    pub enum RollingIndexState {
        /// `Pending`: waiting for its turn.
        Pending,
        /// `Running`: building the index.
        Running,
        /// `Done`.
        Done,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn round_trips_like_csharp() {
        let json = r#"{"ActiveDeployments":{"A":{"State":"Running","CreatedAt":"2024-01-02T03:04:05.1234567Z","StartedAt":"2024-01-02T03:04:06.0000000Z","FinishedAt":null}},"RaftCommandIndex":9}"#;
        let rolling: RollingIndex = serde_json::from_str(json).unwrap();
        let deployment = &rolling.active_deployments["A"];
        assert_eq!(deployment.state, RollingIndexState::Running);
        assert_eq!(
            deployment.started_at,
            Some(Utc.with_ymd_and_hms(2024, 1, 2, 3, 4, 6).unwrap())
        );
        assert_eq!(serde_json::to_string(&rolling).unwrap(), json);
    }
}
