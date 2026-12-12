//! Port of `Raven.Client/Documents/Operations/GetCollectionStatisticsOperation.cs`,
//! `GetDetailedCollectionStatisticsOperation.cs` and `CollectionStatistics.cs`
//! (`CollectionStatistics`, `DetailedCollectionStatistics`, `CollectionDetails`).

use super::MaintenanceOperation;
use crate::documents::conventions::DocumentConventions;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::Size;
use serde::Deserialize;
use std::collections::HashMap;

/// Port of `CollectionStatistics`: database counts and the number of documents in each
/// collection.
///
/// C# keys `collections` case-insensitively; the keys here are the names the server sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CollectionStatistics {
    /// Port of `CountOfDocuments`.
    #[serde(default)]
    pub count_of_documents: i64,
    /// Port of `CountOfConflicts`.
    #[serde(default)]
    pub count_of_conflicts: i64,
    /// Port of `CountOfRevisionDocuments`.
    #[serde(default)]
    pub count_of_revision_documents: i64,
    /// Port of `CountOfTombstones`.
    #[serde(default)]
    pub count_of_tombstones: i64,
    /// Port of `CountOfTimeSeriesDeletedRanges`.
    #[serde(default)]
    pub count_of_time_series_deleted_ranges: i64,
    /// Port of `CountOfDocumentsConflicts`.
    #[serde(default)]
    pub count_of_documents_conflicts: i64,
    /// Port of `CountOfAttachments`.
    #[serde(default)]
    pub count_of_attachments: i64,
    /// Port of `CountOfCounterEntries`.
    #[serde(default)]
    pub count_of_counter_entries: i64,
    /// Port of `CountOfTimeSeriesSegments`.
    #[serde(default)]
    pub count_of_time_series_segments: i64,
    /// Port of `Collections`: the number of documents in each collection.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub collections: HashMap<String, i64>,
}

/// Port of `DetailedCollectionStatistics`: database counts and the details of each
/// collection.
///
/// C# keys `collections` case-insensitively; the keys here are the names the server sent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DetailedCollectionStatistics {
    /// Port of `CountOfDocuments`.
    #[serde(default)]
    pub count_of_documents: i64,
    /// Port of `CountOfConflicts`.
    #[serde(default)]
    pub count_of_conflicts: i64,
    /// Port of `CountOfRevisionDocuments`.
    #[serde(default)]
    pub count_of_revision_documents: i64,
    /// Port of `CountOfTombstones`.
    #[serde(default)]
    pub count_of_tombstones: i64,
    /// Port of `CountOfTimeSeriesDeletedRanges`.
    #[serde(default)]
    pub count_of_time_series_deleted_ranges: i64,
    /// Port of `CountOfDocumentsConflicts`.
    #[serde(default)]
    pub count_of_documents_conflicts: i64,
    /// Port of `CountOfAttachments`.
    #[serde(default)]
    pub count_of_attachments: i64,
    /// Port of `CountOfCounterEntries`.
    #[serde(default)]
    pub count_of_counter_entries: i64,
    /// Port of `CountOfTimeSeriesSegments`.
    #[serde(default)]
    pub count_of_time_series_segments: i64,
    /// Port of `Collections`: the details of each collection.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub collections: HashMap<String, CollectionDetails>,
}

/// Port of `CollectionDetails`: the counts and sizes of one collection.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct CollectionDetails {
    /// Port of `Name`.
    #[serde(default)]
    pub name: String,
    /// Port of `CountOfDocuments`.
    #[serde(default)]
    pub count_of_documents: i64,
    /// Port of `CountOfTombstones`.
    #[serde(default)]
    pub count_of_tombstones: i64,
    /// Port of `CountOfRevisions`.
    #[serde(default)]
    pub count_of_revisions: i64,
    /// Port of `CountOfTimeSeriesDeletedRanges`.
    #[serde(default)]
    pub count_of_time_series_deleted_ranges: i64,
    /// Port of `CountOfCounterEntries`.
    #[serde(default)]
    pub count_of_counter_entries: i64,
    /// Port of `CountOfTimeSeriesSegments`.
    #[serde(default)]
    pub count_of_time_series_segments: i64,
    /// Port of `TimeSeriesSegmentsSize`.
    #[serde(default)]
    pub time_series_segments_size: Option<Size>,
    /// Port of `Size`.
    #[serde(default)]
    pub size: Option<Size>,
    /// Port of `DocumentsSize`.
    #[serde(default)]
    pub documents_size: Option<Size>,
    /// Port of `TombstonesSize`.
    #[serde(default)]
    pub tombstones_size: Option<Size>,
    /// Port of `RevisionsSize`.
    #[serde(default)]
    pub revisions_size: Option<Size>,
    /// Port of `TimeSeriesDeletedRangesSize`.
    #[serde(default)]
    pub time_series_deleted_ranges_size: Option<Size>,
    /// Port of `CounterEntriesSize`.
    #[serde(default)]
    pub counter_entries_size: Option<Size>,
}

/// Reads the number of documents in each collection of a database.
#[derive(Debug, Clone, Default)]
pub struct GetCollectionStatisticsOperation;

impl GetCollectionStatisticsOperation {
    /// Port of `GetCollectionStatisticsOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetCollectionStatisticsOperation {
    type Command = GetCollectionStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetCollectionStatisticsCommand::default())
    }
}

/// `GET /databases/{db}/collections/stats`: the command of
/// [`GetCollectionStatisticsOperation`].
#[derive(Debug, Clone, Default)]
pub struct GetCollectionStatisticsCommand {
    result: Option<CollectionStatistics>,
}

impl GetCollectionStatisticsCommand {
    /// A command reading the collection statistics.
    pub fn new() -> Self {
        Self::default()
    }
}

impl RavenCommand for GetCollectionStatisticsCommand {
    type Result = CollectionStatistics;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/collections/stats",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the collection statistics")?);
        Ok(())
    }

    fn into_result(self) -> CollectionStatistics {
        take_result(self.result, "GetCollectionStatisticsCommand")
    }
}

/// Reads the counts and sizes of each collection of a database.
#[derive(Debug, Clone, Default)]
pub struct GetDetailedCollectionStatisticsOperation;

impl GetDetailedCollectionStatisticsOperation {
    /// Port of `GetDetailedCollectionStatisticsOperation()`.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetDetailedCollectionStatisticsOperation {
    type Command = GetDetailedCollectionStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetDetailedCollectionStatisticsCommand::default())
    }
}

/// `GET /databases/{db}/collections/stats/detailed`: the command of
/// [`GetDetailedCollectionStatisticsOperation`].
#[derive(Debug, Clone, Default)]
pub struct GetDetailedCollectionStatisticsCommand {
    result: Option<DetailedCollectionStatistics>,
}

impl GetDetailedCollectionStatisticsCommand {
    /// A command reading the detailed collection statistics.
    pub fn new() -> Self {
        Self::default()
    }
}

impl RavenCommand for GetDetailedCollectionStatisticsCommand {
    type Result = DetailedCollectionStatistics;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/collections/stats/detailed",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(parse(response, "the detailed collection statistics")?);
        Ok(())
    }

    fn into_result(self) -> DetailedCollectionStatistics {
        take_result(self.result, "GetDetailedCollectionStatisticsCommand")
    }
}

fn parse<T: serde::de::DeserializeOwned>(response: Option<&[u8]>, what: &str) -> Result<T> {
    let Some(response) = response else {
        return Err(Error::invalid_response());
    };
    serde_json::from_slice(response).map_err(|e| Error::deserialization(what, e))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_server_responses() {
        let mut command = GetCollectionStatisticsCommand::new();
        command
            .set_response(
                Some(br#"{"CountOfDocuments":3,"CountOfConflicts":0,"Collections":{"Users":2,"@empty":1}}"#),
                false,
            )
            .unwrap();
        let stats = command.into_result();
        assert_eq!(stats.count_of_documents, 3);
        assert_eq!(stats.collections["Users"], 2);

        let mut command = GetDetailedCollectionStatisticsCommand::new();
        command
            .set_response(
                Some(br#"{"CountOfDocuments":2,"Collections":{"Users":{"Name":"Users","CountOfDocuments":2,"Size":{"HumaneSize":"8 KBytes","SizeInBytes":8192},"DocumentsSize":{"HumaneSize":"1 KBytes","SizeInBytes":1024}}}}"#),
                false,
            )
            .unwrap();
        let stats = command.into_result();
        let users = &stats.collections["Users"];
        assert_eq!(users.name, "Users");
        assert_eq!(users.size.unwrap().size_in_bytes, 8192);
        assert!(
            GetCollectionStatisticsCommand::new()
                .set_response(None, false)
                .is_err()
        );
    }
}
