//! Port of `Raven.Client/Documents/Operations/GetEssentialStatisticsOperation.cs`,
//! `GetDetailedStatisticsOperation.cs`, `EssentialDatabaseStatistics.cs`,
//! `DetailedDatabaseStatistics.cs`, `AbstractDatabaseStatistics.cs` and
//! `EssentialIndexInformation.cs`.
//!
//! As in [`IndexInformation`](super::IndexInformation), the index enums of
//! `EssentialIndexInformation` are those of [`documents::indexes`](crate::documents::indexes).

use super::{DatabaseStatistics, MaintenanceOperation};
use crate::documents::conventions::DocumentConventions;
use crate::documents::data_archival::ArchivedDataProcessingBehavior;
use crate::documents::indexes::{IndexLockMode, IndexPriority, IndexSourceType, IndexType};
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::ops::Deref;

/// Port of `EssentialDatabaseStatistics` (the counts of `AbstractDatabaseStatistics`): the
/// cheap-to-compute statistics of a database.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct EssentialDatabaseStatistics {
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
    pub indexes: Vec<EssentialIndexInformation>,
}

/// Port of `EssentialIndexInformation`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct EssentialIndexInformation {
    /// Port of `Name`.
    #[serde(default)]
    pub name: String,
    /// Port of `LockMode`.
    #[serde(default)]
    pub lock_mode: IndexLockMode,
    /// Port of `Priority`.
    #[serde(default)]
    pub priority: IndexPriority,
    /// Port of `Type`.
    #[serde(default, rename = "Type")]
    pub index_type: IndexType,
    /// Port of `SourceType`.
    #[serde(default)]
    pub source_type: IndexSourceType,
    /// Port of `ArchivedDataProcessingBehavior`.
    #[serde(default)]
    pub archived_data_processing_behavior: Option<ArchivedDataProcessingBehavior>,
}

/// Port of `DetailedDatabaseStatistics`: the [`DatabaseStatistics`] (which it dereferences
/// to) and the counts that are more expensive to compute.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DetailedDatabaseStatistics {
    /// The statistics `DetailedDatabaseStatistics` inherits.
    #[serde(flatten)]
    pub statistics: DatabaseStatistics,
    /// Port of `CountOfIdentities`.
    #[serde(default)]
    pub count_of_identities: i64,
    /// Port of `CountOfCompareExchange`.
    #[serde(default)]
    pub count_of_compare_exchange: i64,
    /// Port of `CountOfCompareExchangeTombstones`.
    #[serde(default)]
    pub count_of_compare_exchange_tombstones: i64,
    /// Port of `CountOfTimeSeriesDeletedRanges`.
    #[serde(default)]
    pub count_of_time_series_deleted_ranges: i64,
    /// Port of `CountOfRemoteAttachments` (7.2): the attachments whose content was uploaded
    /// to remote storage.
    #[serde(default)]
    pub count_of_remote_attachments: i64,
}

impl Deref for DetailedDatabaseStatistics {
    type Target = DatabaseStatistics;

    fn deref(&self) -> &DatabaseStatistics {
        &self.statistics
    }
}

/// Reads the essential statistics of a database (counts of documents, revisions,
/// attachments, … and the indexes), which the server computes cheaply.
#[derive(Debug, Clone, Default)]
pub struct GetEssentialStatisticsOperation {
    debug_tag: Option<String>,
}

impl GetEssentialStatisticsOperation {
    /// Port of `GetEssentialStatisticsOperation()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of the internal `GetEssentialStatisticsOperation(debugTag)`: appends `debug_tag`
    /// as the query string.
    #[allow(dead_code)] // The C# constructor is internal; used by tests.
    pub(crate) fn with_debug_tag(debug_tag: impl Into<String>) -> Self {
        Self {
            debug_tag: Some(debug_tag.into()),
        }
    }
}

impl MaintenanceOperation for GetEssentialStatisticsOperation {
    type Command = GetEssentialStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetEssentialStatisticsCommand::new(self.debug_tag.clone()))
    }
}

/// `GET /databases/{db}/stats/essential`: the command of
/// [`GetEssentialStatisticsOperation`].
#[derive(Debug, Clone)]
pub struct GetEssentialStatisticsCommand {
    inner: StatisticsCommand<EssentialDatabaseStatistics>,
}

impl GetEssentialStatisticsCommand {
    /// Port of `GetEssentialStatisticsCommand(debugTag)`.
    pub fn new(debug_tag: Option<String>) -> Self {
        Self {
            inner: StatisticsCommand::new("stats/essential", debug_tag, "the essential statistics"),
        }
    }

    /// Port of the internal `GetEssentialStatisticsCommand(debugTag, nodeTag)`: reads the
    /// statistics of the given node.
    pub fn with_selected_node_tag(mut self, node_tag: impl Into<String>) -> Self {
        self.inner.node_tag = Some(node_tag.into());
        self
    }
}

/// Reads the detailed statistics of a database: the [`DatabaseStatistics`] and the counts
/// of identities, compare exchange entries and deleted time series ranges.
#[derive(Debug, Clone, Default)]
pub struct GetDetailedStatisticsOperation {
    debug_tag: Option<String>,
}

impl GetDetailedStatisticsOperation {
    /// Port of `GetDetailedStatisticsOperation()`.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of the internal `GetDetailedStatisticsOperation(debugTag)`: appends `debug_tag`
    /// as the query string.
    #[allow(dead_code)] // The C# constructor is internal; used by tests.
    pub(crate) fn with_debug_tag(debug_tag: impl Into<String>) -> Self {
        Self {
            debug_tag: Some(debug_tag.into()),
        }
    }
}

impl MaintenanceOperation for GetDetailedStatisticsOperation {
    type Command = GetDetailedStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetDetailedStatisticsCommand::new(self.debug_tag.clone()))
    }
}

/// `GET /databases/{db}/stats/detailed`: the command of [`GetDetailedStatisticsOperation`].
#[derive(Debug, Clone)]
pub struct GetDetailedStatisticsCommand {
    inner: StatisticsCommand<DetailedDatabaseStatistics>,
}

impl GetDetailedStatisticsCommand {
    /// Port of `GetDetailedStatisticsCommand(debugTag)`.
    pub fn new(debug_tag: Option<String>) -> Self {
        Self {
            inner: StatisticsCommand::new("stats/detailed", debug_tag, "the detailed statistics"),
        }
    }

    /// Port of the internal `GetDetailedStatisticsCommand(debugTag, nodeTag)`: reads the
    /// statistics of the given node.
    pub fn with_selected_node_tag(mut self, node_tag: impl Into<String>) -> Self {
        self.inner.node_tag = Some(node_tag.into());
        self
    }
}

/// What the statistics commands share: a GET of `path` with an optional debug tag as the
/// query string.
#[derive(Debug, Clone)]
pub(crate) struct StatisticsCommand<T> {
    path: &'static str,
    debug_tag: Option<String>,
    node_tag: Option<String>,
    what: &'static str,
    result: Option<T>,
}

impl<T: DeserializeOwned> StatisticsCommand<T> {
    pub(crate) fn new(path: &'static str, debug_tag: Option<String>, what: &'static str) -> Self {
        Self {
            path,
            debug_tag,
            node_tag: None,
            what,
            result: None,
        }
    }

    fn create_request(&self, node: &ServerNode) -> RavenRequest {
        let mut url = format!("{}/databases/{}/{}", node.url, node.database, self.path);
        if let Some(debug_tag) = &self.debug_tag {
            url.push('?');
            url.push_str(debug_tag);
        }
        RavenRequest::get(url)
    }

    fn set_response(&mut self, response: Option<&[u8]>) -> Result<()> {
        let Some(response) = response else {
            return Err(Error::invalid_response());
        };
        self.result = Some(
            serde_json::from_slice(response).map_err(|e| Error::deserialization(self.what, e))?,
        );
        Ok(())
    }
}

macro_rules! statistics_command {
    ($command:ident, $result:ty) => {
        impl RavenCommand for $command {
            type Result = $result;

            fn is_read_request(&self) -> bool {
                true
            }

            fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
                Ok(self.inner.create_request(node))
            }

            fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
                self.inner.set_response(response)
            }

            fn into_result(self) -> $result {
                take_result(self.inner.result, stringify!($command))
            }

            fn selected_node_tag(&self) -> Option<&str> {
                self.inner.node_tag.as_deref()
            }
        }
    };
}

statistics_command!(GetEssentialStatisticsCommand, EssentialDatabaseStatistics);
statistics_command!(GetDetailedStatisticsCommand, DetailedDatabaseStatistics);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_server_responses() {
        let mut command = GetEssentialStatisticsCommand::new(None);
        command
            .set_response(
                Some(br#"{"CountOfIndexes":1,"CountOfDocuments":9,"CountOfTimeSeriesSegments":2,"Indexes":[{"Name":"Users/ByName","LockMode":"Unlock","Priority":"Normal","Type":"Map","SourceType":"Documents","ArchivedDataProcessingBehavior":"ExcludeArchived","IsStale":false}]}"#),
                false,
            )
            .unwrap();
        let stats = command.into_result();
        assert_eq!(stats.count_of_documents, 9);
        assert_eq!(stats.indexes[0].name, "Users/ByName");
        assert_eq!(stats.indexes[0].lock_mode, IndexLockMode::Unlock);
        assert_eq!(stats.indexes[0].priority, IndexPriority::Normal);
        assert_eq!(stats.indexes[0].index_type, IndexType::Map);
        assert_eq!(stats.indexes[0].source_type, IndexSourceType::Documents);
        assert_eq!(
            stats.indexes[0].archived_data_processing_behavior,
            Some(ArchivedDataProcessingBehavior::ExcludeArchived)
        );

        let mut command = GetDetailedStatisticsCommand::new(None);
        command
            .set_response(
                Some(br#"{"CountOfDocuments":9,"CountOfTombstones":1,"CountOfIdentities":2,"CountOfCompareExchange":1,"CountOfCompareExchangeTombstones":0,"CountOfTimeSeriesDeletedRanges":1,"CountOfRemoteAttachments":4,"Indexes":[],"SizeOnDisk":{"HumaneSize":"1 MBytes","SizeInBytes":1048576},"Is64Bit":true}"#),
                false,
            )
            .unwrap();
        let stats = command.into_result();
        assert_eq!(stats.count_of_documents, 9);
        assert_eq!(stats.statistics.count_of_tombstones, 1);
        assert_eq!(stats.count_of_identities, 2);
        assert_eq!(stats.count_of_compare_exchange, 1);
        assert_eq!(stats.count_of_time_series_deleted_ranges, 1);
        assert_eq!(stats.count_of_remote_attachments, 4);
        assert!(stats.is_64_bit);
        assert_eq!(stats.size_on_disk.unwrap().size_in_bytes, 1048576);

        assert!(
            GetDetailedStatisticsCommand::new(None)
                .set_response(None, false)
                .is_err()
        );
    }
}
