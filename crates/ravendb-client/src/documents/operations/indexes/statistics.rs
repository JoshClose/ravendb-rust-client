//! Ports of `Raven.Client/Documents/Operations/Indexes/GetIndexStatisticsOperation.cs`,
//! `GetIndexesStatisticsOperation.cs`, `GetIndexingStatusOperation.cs` and
//! `GetIndexPerformanceStatisticsOperation.cs`.

use super::{Results, append_names, read};
use crate::documents::conventions::DocumentConventions;
use crate::documents::indexes::{IndexPerformanceStats, IndexStats, IndexingStatus};
use crate::documents::operations::MaintenanceOperation;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;

/// Gets the statistics of an index (C#'s `GetIndexStatisticsOperation`). Fails with
/// [`Error::IndexDoesNotExist`] if there is no such index.
#[derive(Debug, Clone)]
pub struct GetIndexStatisticsOperation {
    index_name: String,
}

impl GetIndexStatisticsOperation {
    /// An operation getting the statistics of the index named `index_name`.
    pub fn new(index_name: impl Into<String>) -> Self {
        Self {
            index_name: index_name.into(),
        }
    }
}

impl MaintenanceOperation for GetIndexStatisticsOperation {
    type Command = GetIndexStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexStatisticsCommand {
            index_name: self.index_name.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{database}/indexes/stats?name=…` (C#'s private
/// `GetIndexStatisticsOperation.GetIndexStatisticsCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexStatisticsCommand {
    index_name: String,
    result: Option<IndexStats>,
}

impl RavenCommand for GetIndexStatisticsCommand {
    type Result = IndexStats;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/indexes/stats?name={}",
            node.url,
            node.database,
            escape_data_string(&self.index_name)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results: Results<IndexStats> = read(response, "the index statistics")?;
        if results.results.len() != 1 {
            return Err(Error::invalid_response());
        }
        self.result = results.results.into_iter().next();
        Ok(())
    }

    fn into_result(self) -> IndexStats {
        take_result(self.result, "GetIndexStatisticsCommand")
    }
}

/// Gets the statistics of every index (C#'s `GetIndexesStatisticsOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetIndexesStatisticsOperation;

impl GetIndexesStatisticsOperation {
    /// The operation.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetIndexesStatisticsOperation {
    type Command = GetIndexesStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexesStatisticsCommand { result: None })
    }
}

/// `GET /databases/{database}/indexes/stats` (C#'s
/// `GetIndexesStatisticsOperation.GetIndexesStatisticsCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexesStatisticsCommand {
    result: Option<Vec<IndexStats>>,
}

impl RavenCommand for GetIndexesStatisticsCommand {
    type Result = Vec<IndexStats>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/indexes/stats",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results: Results<IndexStats> = read(response, "the index statistics")?;
        self.result = Some(results.results);
        Ok(())
    }

    fn into_result(self) -> Vec<IndexStats> {
        take_result(self.result, "GetIndexesStatisticsCommand")
    }
}

/// Gets whether indexing runs, in the database and for each index (C#'s
/// `GetIndexingStatusOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetIndexingStatusOperation;

impl GetIndexingStatusOperation {
    /// The operation.
    pub fn new() -> Self {
        Self
    }
}

impl MaintenanceOperation for GetIndexingStatusOperation {
    type Command = GetIndexingStatusCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexingStatusCommand { result: None })
    }
}

/// `GET /databases/{database}/indexes/status` (C#'s
/// `GetIndexingStatusOperation.GetIndexingStatusCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexingStatusCommand {
    result: Option<IndexingStatus>,
}

impl RavenCommand for GetIndexingStatusCommand {
    type Result = IndexingStatus;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/indexes/status",
            node.url, node.database
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = Some(read(response, "the indexing status")?);
        Ok(())
    }

    fn into_result(self) -> IndexingStatus {
        take_result(self.result, "GetIndexingStatusCommand")
    }
}

/// Gets the recent indexing batches of some or all indexes (C#'s
/// `GetIndexPerformanceStatisticsOperation`).
#[derive(Debug, Clone, Default)]
pub struct GetIndexPerformanceStatisticsOperation {
    index_names: Vec<String>,
}

impl GetIndexPerformanceStatisticsOperation {
    /// An operation for every index.
    pub fn new() -> Self {
        Self::default()
    }

    /// An operation for the named indexes.
    pub fn for_indexes<I, S>(index_names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            index_names: index_names.into_iter().map(Into::into).collect(),
        }
    }
}

impl MaintenanceOperation for GetIndexPerformanceStatisticsOperation {
    type Command = GetIndexPerformanceStatisticsCommand;

    fn get_command(&self, _conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(GetIndexPerformanceStatisticsCommand {
            index_names: self.index_names.clone(),
            result: None,
        })
    }
}

/// `GET /databases/{database}/indexes/performance[?&name=…]` (C#'s
/// `GetIndexPerformanceStatisticsOperation.GetIndexPerformanceStatisticsCommand`).
#[derive(Debug, Clone)]
pub struct GetIndexPerformanceStatisticsCommand {
    index_names: Vec<String>,
    result: Option<Vec<IndexPerformanceStats>>,
}

impl RavenCommand for GetIndexPerformanceStatisticsCommand {
    type Result = Vec<IndexPerformanceStats>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!(
            "{}/databases/{}/indexes/performance",
            node.url, node.database
        );
        append_names(&mut url, &self.index_names);
        Ok(RavenRequest::get(url))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        let results: Results<IndexPerformanceStats> =
            read(response, "the index performance statistics")?;
        self.result = Some(results.results);
        Ok(())
    }

    fn into_result(self) -> Vec<IndexPerformanceStats> {
        take_result(self.result, "GetIndexPerformanceStatisticsCommand")
    }
}
