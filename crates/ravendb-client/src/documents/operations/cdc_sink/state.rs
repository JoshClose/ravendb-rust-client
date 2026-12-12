//! Ports of `Raven.Client/Documents/Operations/CdcSink/CdcSinkProcessState.cs` and
//! `CdcSinkTaskState.cs` (with `CdcSinkTableLoadState`): the progress documents of a CDC sink.

use crate::http::server_node::null_as_default;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Port of `CdcSinkProcessState`: the node running a CDC sink, as the cluster stores it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkProcessState {
    /// Port of `NodeTag`.
    pub node_tag: Option<String>,
    /// Port of `ConfigurationName`.
    pub configuration_name: Option<String>,
}

impl CdcSinkProcessState {
    /// Port of `GenerateItemName`: `values/{database}/cdcsink/{configuration}`.
    pub fn generate_item_name(database_name: &str, configuration_name: &str) -> String {
        format!("values/{database_name}/cdcsink/{configuration_name}")
    }
}

/// Port of `CdcSinkTaskState`: where a CDC sink is in the source's change stream, stored in
/// the `@cdc-states` collection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkTaskState {
    /// Port of `LastLsn`: the last change read (LSN or GTID).
    pub last_lsn: Option<String>,
    /// Port of `Tables`: the initial load of each table, by table name (C# compares the names
    /// case-insensitively).
    #[serde(deserialize_with = "null_as_default")]
    pub tables: HashMap<String, CdcSinkTableLoadState>,
    /// Port of `ConfigurationName`.
    pub configuration_name: Option<String>,
}

impl CdcSinkTaskState {
    /// Port of `CollectionName`.
    pub const COLLECTION_NAME: &'static str = "@cdc-states";

    /// Port of `GetDocumentId`: `@cdc-states/{configuration}`.
    pub fn document_id(configuration_name: &str) -> String {
        format!("{}/{configuration_name}", Self::COLLECTION_NAME)
    }
}

/// Port of `CdcSinkTableLoadState`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
#[non_exhaustive]
pub struct CdcSinkTableLoadState {
    /// Port of `InitialLoadCompleted`.
    pub initial_load_completed: bool,
    /// Port of `LastKeyValues`: where the initial load is.
    pub last_key_values: Option<Vec<String>>,
    /// Port of `KeyColumns`.
    pub key_columns: Option<Vec<String>>,
}
