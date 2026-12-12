//! Port of `Raven.Client/Documents/Operations/TimeSeries/GetMultipleTimeSeriesRangesCommand.cs`
//! (internal in C#, where sharded sessions use it).

use super::{TimeSeriesDetails, TimeSeriesRange};
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt::Write;

/// Port of `GetMultipleTimeSeriesRangesCommand.Response`: the ranges read for each document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetMultipleTimeSeriesRangesResponse {
    /// Port of `Results`: one item per document.
    #[serde(default)]
    pub results: Vec<TimeSeriesDetails>,
}

/// Port of `GetMultipleTimeSeriesRangesCommand.RequestBody`.
#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct RangesBody<'a> {
    ranges_per_document_id: &'a BTreeMap<String, Vec<TimeSeriesRange>>,
}

/// `POST /databases/{db}/timeseries/ranges` with the ranges of several documents as its body.
/// The result is `None` when the server answers 404.
#[derive(Debug, Clone)]
pub struct GetMultipleTimeSeriesRangesCommand {
    body: RequestBody,
    start: i32,
    page_size: i32,
    return_full_results: bool,
    result: Option<GetMultipleTimeSeriesRangesResponse>,
}

impl GetMultipleTimeSeriesRangesCommand {
    /// Port of `GetMultipleTimeSeriesRangesCommand(conventions, ranges)`: `ranges` maps
    /// document ids to the ranges to read from them.
    pub fn new(ranges: &BTreeMap<String, Vec<TimeSeriesRange>>) -> Result<Self> {
        Ok(Self {
            body: RequestBody::json(&RangesBody {
                ranges_per_document_id: ranges,
            })?,
            start: 0,
            page_size: i32::MAX,
            return_full_results: false,
            result: None,
        })
    }

    /// Port of `start`: how many entries to skip.
    pub fn start(mut self, start: i32) -> Self {
        self.start = start;
        self
    }

    /// Port of `pageSize`: how many entries to read at most (all by default).
    pub fn page_size(mut self, page_size: i32) -> Self {
        self.page_size = page_size;
        self
    }

    /// Port of `returnFullResults`.
    pub fn return_full_results(mut self, return_full_results: bool) -> Self {
        self.return_full_results = return_full_results;
        self
    }
}

impl RavenCommand for GetMultipleTimeSeriesRangesCommand {
    type Result = Option<GetMultipleTimeSeriesRangesResponse>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/timeseries/ranges", node.url, node.database);
        // Port of a C# bug (GetMultipleTimeSeriesRangesCommand.CreateRequest): the options are
        // appended with '&' although the URL has no query string yet, so the server never
        // sees them. Kept as is so the port sends what C# sends.
        if self.start > 0 {
            let _ = write!(url, "&start={}", self.start);
        }
        if self.page_size < i32::MAX {
            let _ = write!(url, "&pageSize={}", self.page_size);
        }
        if self.return_full_results {
            url.push_str("&full=True");
        }
        Ok(RavenRequest::post(url).with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            Some(response) => Some(
                serde_json::from_slice(response)
                    .map_err(|e| Error::deserialization("the time-series ranges", e))?,
            ),
            None => None,
        };
        Ok(())
    }

    fn into_result(self) -> Option<GetMultipleTimeSeriesRangesResponse> {
        self.result
    }
}
