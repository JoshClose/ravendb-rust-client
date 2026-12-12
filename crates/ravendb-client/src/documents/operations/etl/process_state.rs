//! Port of `Raven.Client/Documents/Operations/ETL/EtlProcessState.cs`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

/// Port of `EtlProcessState`: how far an ETL transformation got, as the server stores it
/// (in the compare-exchange item [`EtlProcessState::generate_item_name`] names).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct EtlProcessState {
    /// Port of `ConfigurationName`.
    pub configuration_name: Option<String>,
    /// Port of `TransformationName`.
    pub transformation_name: Option<String>,
    /// Port of `LastProcessedEtagPerDbId`: the last etag processed, by database id.
    #[serde(deserialize_with = "crate::http::server_node::null_as_default")]
    pub last_processed_etag_per_db_id: HashMap<String, i64>,
    /// Port of `ChangeVector`.
    pub change_vector: Option<String>,
    /// Port of `NodeTag`.
    pub node_tag: Option<String>,
    /// Port of `SkippedTimeSeriesDocs`: documents whose time series are loaded with the
    /// document, because the time series arrived first.
    pub skipped_time_series_docs: Option<HashSet<String>>,
    /// Port of `LastBatchTime`.
    #[serde(with = "crate::serde::date_time::option")]
    pub last_batch_time: Option<DateTime<Utc>>,
}

impl EtlProcessState {
    /// Port of `GetLastProcessedEtag`: the last etag processed from `db_id` (0 if none).
    pub fn last_processed_etag(&self, db_id: &str, _node_tag: &str) -> i64 {
        self.last_processed_etag_per_db_id
            .get(db_id)
            .copied()
            .unwrap_or(0)
    }

    /// Port of `GenerateItemName`: the key of the state of a transformation,
    /// `values/{database}/etl/{configuration}/{transformation}` (names in lower case).
    pub fn generate_item_name(
        database_name: &str,
        configuration_name: &str,
        transformation_name: &str,
    ) -> String {
        format!(
            "values/{database_name}/etl/{}/{}",
            configuration_name.to_lowercase(),
            transformation_name.to_lowercase()
        )
    }
}
