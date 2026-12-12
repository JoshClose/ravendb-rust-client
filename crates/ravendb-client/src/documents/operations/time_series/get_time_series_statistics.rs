//! Port of `Raven.Client/Documents/Operations/TimeSeries/GetTimeSeriesStatisticsOperation.cs`.

use super::TimeSeriesStatistics;
use crate::documents::DocumentStore;
use crate::documents::conventions::DocumentConventions;
use crate::documents::operations::Operation;
use crate::exceptions::{Error, Result};
use crate::http::{HttpCache, RavenCommand, RavenRequest, ServerNode};
use crate::util::escape_data_string;

/// Reads the name, number of entries, first and last timestamp of every time series of a
/// document. The result is `None` when the document doesn't exist.
#[derive(Debug, Clone)]
pub struct GetTimeSeriesStatisticsOperation {
    document_id: String,
}

impl GetTimeSeriesStatisticsOperation {
    /// Port of `GetTimeSeriesStatisticsOperation(documentId)`.
    pub fn new(document_id: impl Into<String>) -> Self {
        Self {
            document_id: document_id.into(),
        }
    }
}

impl Operation for GetTimeSeriesStatisticsOperation {
    type Command = GetTimeSeriesStatisticsCommand;

    fn get_command(
        &self,
        _store: &DocumentStore,
        _conventions: &DocumentConventions,
        _cache: &HttpCache,
    ) -> Result<GetTimeSeriesStatisticsCommand> {
        Ok(GetTimeSeriesStatisticsCommand::new(
            self.document_id.clone(),
        ))
    }
}

/// `GET /databases/{db}/timeseries/stats?docId=…` (C#'s
/// `GetTimeSeriesStatisticsOperation.GetTimeSeriesStatisticsCommand`).
#[derive(Debug, Clone)]
pub struct GetTimeSeriesStatisticsCommand {
    document_id: String,
    result: Option<TimeSeriesStatistics>,
}

impl GetTimeSeriesStatisticsCommand {
    /// A command reading the statistics of `document_id`.
    pub fn new(document_id: impl Into<String>) -> Self {
        Self {
            document_id: document_id.into(),
            result: None,
        }
    }
}

impl RavenCommand for GetTimeSeriesStatisticsCommand {
    type Result = Option<TimeSeriesStatistics>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        Ok(RavenRequest::get(format!(
            "{}/databases/{}/timeseries/stats?docId={}",
            node.url,
            node.database,
            escape_data_string(&self.document_id)
        )))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            Some(response) => Some(
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the time-series statistics", e))?,
            ),
            None => None,
        };
        Ok(())
    }

    fn into_result(self) -> Option<TimeSeriesStatistics> {
        self.result
    }
}
