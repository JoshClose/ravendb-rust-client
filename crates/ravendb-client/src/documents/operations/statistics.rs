//! Port of `Raven.Client/Documents/Operations/GetStatisticsOperation.cs`,
//! `DatabaseStatistics.cs`, `AbstractDatabaseStatistics.cs`, `IndexInformation.cs` and
//! `EssentialIndexInformation.cs`.
//!
//! The index enums of `IndexInformation` (`IndexLockMode`, `IndexPriority`, `IndexType`,
//! `IndexSourceType`, `IndexState`, `ArchivedDataProcessingBehavior`) belong to
//! `Documents.Indexes`, which arrives in Phase 4; until then they are the strings the server
//! sends.

use super::MaintenanceOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::Size;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::time::Duration;

/// Port of `DatabaseStatistics` (with the counts of `AbstractDatabaseStatistics`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DatabaseStatistics {
    /// Port of `CountOfIndexes`.
    #[serde(default)]
    pub count_of_indexes: i32,
    /// Port of `CountOfDocuments`.
    #[serde(default)]
    pub count_of_documents: i64,
    /// Port of `CountOfRevisionDocuments`.
    #[serde(default)]
    pub count_of_revision_documents: i64,
    /// Port of `CountOfDocumentsConflicts`.
    #[serde(default)]
    pub count_of_documents_conflicts: i64,
    /// Port of `CountOfTombstones`.
    #[serde(default)]
    pub count_of_tombstones: i64,
    /// Port of `CountOfConflicts`.
    #[serde(default)]
    pub count_of_conflicts: i64,
    /// Port of `CountOfAttachments`.
    #[serde(default)]
    pub count_of_attachments: i64,
    /// Port of `CountOfCounterEntries`.
    #[serde(default)]
    pub count_of_counter_entries: i64,
    /// Port of `CountOfTimeSeriesSegments`.
    #[serde(default)]
    pub count_of_time_series_segments: i64,
    /// Port of `Indexes`.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub indexes: Vec<IndexInformation>,
    /// Port of `LastDocEtag`.
    #[serde(default)]
    pub last_doc_etag: Option<i64>,
    /// Port of `LastDatabaseEtag`.
    #[serde(default)]
    pub last_database_etag: Option<i64>,
    /// Port of `CountOfUniqueAttachments`.
    #[serde(default)]
    pub count_of_unique_attachments: i64,
    /// Port of `DatabaseChangeVector`.
    #[serde(default)]
    pub database_change_vector: Option<String>,
    /// Port of `DatabaseId`.
    #[serde(default)]
    pub database_id: Option<String>,
    /// Port of `Is64Bit`.
    #[serde(default, rename = "Is64Bit")]
    pub is_64_bit: bool,
    /// Port of `Pager`.
    #[serde(default)]
    pub pager: Option<String>,
    /// Port of `LastIndexingTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_indexing_time: Option<DateTime<Utc>>,
    /// Port of `SizeOnDisk`.
    #[serde(default)]
    pub size_on_disk: Option<Size>,
    /// Port of `TempBuffersSizeOnDisk`.
    #[serde(default)]
    pub temp_buffers_size_on_disk: Option<Size>,
    /// Port of `NumberOfTransactionMergerQueueOperations`.
    #[serde(default)]
    pub number_of_transaction_merger_queue_operations: i32,
}

impl DatabaseStatistics {
    /// Port of `StaleIndexes`: the names of the stale indexes.
    pub fn stale_indexes(&self) -> Vec<&str> {
        self.indexes
            .iter()
            .filter(|index| index.is_stale)
            .map(|index| index.name.as_str())
            .collect()
    }
}

/// Port of `IndexInformation` (with `EssentialIndexInformation`).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IndexInformation {
    /// Port of `Name`.
    #[serde(default)]
    pub name: String,
    /// Port of `LockMode` (`Unlock`, `LockedIgnore`, `LockedError`).
    #[serde(default)]
    pub lock_mode: Option<String>,
    /// Port of `Priority` (`Low`, `Normal`, `High`).
    #[serde(default)]
    pub priority: Option<String>,
    /// Port of `Type` (`Map`, `MapReduce`, `AutoMap`, …).
    #[serde(default, rename = "Type")]
    pub index_type: Option<String>,
    /// Port of `SourceType` (`Documents`, `Counters`, `TimeSeries`).
    #[serde(default)]
    pub source_type: Option<String>,
    /// Port of `ArchivedDataProcessingBehavior`.
    #[serde(default)]
    pub archived_data_processing_behavior: Option<String>,
    /// Port of `IsStale`.
    #[serde(default)]
    pub is_stale: bool,
    /// Port of `State` (`Normal`, `Disabled`, `Idle`, `Error`).
    #[serde(default)]
    pub state: Option<String>,
    /// Port of `LastIndexingTime`.
    #[serde(default, with = "crate::serde::date_time::option")]
    pub last_indexing_time: Option<DateTime<Utc>>,
}

/// Reads the statistics of a database.
#[derive(Debug, Clone, Default)]
pub struct GetStatisticsOperation {
    debug_tag: Option<String>,
    node_tag: Option<String>,
}

impl GetStatisticsOperation {
    /// Port of `GetStatisticsOperation()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of the internal `GetStatisticsOperation(debugTag, nodeTag)`: the health check
    /// sends `failure=check` to a given node.
    #[allow(dead_code)] // Used by the request executor's health check (agent a).
    pub(crate) fn with_debug_tag(debug_tag: impl Into<String>, node_tag: Option<&str>) -> Self {
        Self {
            debug_tag: Some(debug_tag.into()),
            node_tag: node_tag.map(str::to_owned),
        }
    }
}

impl MaintenanceOperation for GetStatisticsOperation {
    type Command = GetStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<GetStatisticsCommand> {
        Ok(GetStatisticsCommand {
            debug_tag: self.debug_tag.clone(),
            node_tag: self.node_tag.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{db}/stats` (C#'s internal `GetStatisticsOperation.GetStatisticsCommand`),
/// with a 15-second timeout.
#[derive(Debug, Clone)]
pub struct GetStatisticsCommand {
    debug_tag: Option<String>,
    node_tag: Option<String>,
    result: Option<DatabaseStatistics>,
}

impl RavenCommand for GetStatisticsCommand {
    type Result = DatabaseStatistics;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/stats", node.url, node.database);
        if let Some(debug_tag) = &self.debug_tag {
            url.push('?');
            url.push_str(debug_tag);
        }
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response)
                .map_err(|e| Error::deserialization("the database statistics", e))?,
        );
        Ok(())
    }

    fn into_result(self) -> DatabaseStatistics {
        take_result(self.result, "GetStatisticsCommand")
    }

    fn timeout(&self) -> Option<Duration> {
        Some(Duration::from_secs(15))
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.node_tag.as_deref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_request_like_csharp() {
        let node = ServerNode::new("http://127.0.0.1:8080", "db");
        let command = GetStatisticsOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        let request = command.create_request(&node).unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(request.url, "http://127.0.0.1:8080/databases/db/stats");
        assert!(command.is_read_request());
        assert_eq!(command.timeout(), Some(Duration::from_secs(15)));
        assert_eq!(command.selected_node_tag(), None);

        let command = GetStatisticsOperation::with_debug_tag("failure=check", Some("A"))
            .get_command(&DocumentConventions::default())
            .unwrap();
        assert_eq!(
            command.create_request(&node).unwrap().url,
            "http://127.0.0.1:8080/databases/db/stats?failure=check"
        );
        assert_eq!(command.selected_node_tag(), Some("A"));
    }

    #[test]
    fn reads_captured_statistics() {
        let mut command = GetStatisticsOperation::new()
            .get_command(&DocumentConventions::default())
            .unwrap();
        command
            .set_response(
                Some(include_bytes!(
                    "../../../tests/fixtures/commands/responses/stats.json"
                )),
                false,
            )
            .unwrap();
        let stats = command.into_result();
        assert_eq!(stats.count_of_documents, 3);
        assert_eq!(stats.count_of_indexes, 1);
        assert_eq!(stats.indexes[0].name, "Auto/Users/ByName");
        assert_eq!(stats.indexes[0].index_type.as_deref(), Some("AutoMap"));
        assert!(stats.stale_indexes().is_empty());
        assert!(stats.is_64_bit);
        assert_eq!(stats.last_doc_etag, Some(6));
        assert_eq!(
            stats.size_on_disk.map(|s| s.humane_size()).as_deref(),
            Some("37.6 MBytes")
        );
        assert!(stats.last_indexing_time.is_some());
    }
}
