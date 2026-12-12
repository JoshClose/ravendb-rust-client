//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesDetails.cs`.

use super::TimeSeriesRangeResult;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Port of `TimeSeriesDetails`: the result of
/// [`GetMultipleTimeSeriesOperation`](super::GetMultipleTimeSeriesOperation), the ranges read
/// from each time series of a document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesDetails {
    /// Port of `Id`: the document.
    #[serde(default)]
    pub id: String,
    /// Port of `Values`: the ranges of each time series, by time-series name, in the order
    /// they were asked for.
    #[serde(default)]
    pub values: HashMap<String, Vec<TimeSeriesRangeResult>>,
}
