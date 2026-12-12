//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesStatistics.cs`.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Port of `TimeSeriesStatistics`: the time series of a document, the result of
/// [`GetTimeSeriesStatisticsOperation`](super::GetTimeSeriesStatisticsOperation).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesStatistics {
    /// Port of `DocumentId`.
    #[serde(default)]
    pub document_id: String,
    /// Port of `TimeSeries`: one item per time series.
    #[serde(default)]
    pub time_series: Vec<TimeSeriesItemDetail>,
}

/// Port of `TimeSeriesItemDetail`: the size and time span of one time series.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesItemDetail {
    /// Port of `Name`.
    pub name: String,
    /// Port of `NumberOfEntries`.
    pub number_of_entries: i64,
    /// Port of `StartDate`: the timestamp of the first entry.
    #[serde(with = "crate::serde::date_time")]
    pub start_date: DateTime<Utc>,
    /// Port of `EndDate`: the timestamp of the last entry.
    #[serde(with = "crate::serde::date_time")]
    pub end_date: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serializes_like_to_json() {
        let statistics: TimeSeriesStatistics = serde_json::from_str(
            r#"{"DocumentId":"users/1","TimeSeries":[{"Name":"heartrate","NumberOfEntries":11,"StartDate":"2023-08-20T21:30:00.0000000Z","EndDate":"2023-08-20T23:10:00.0000000Z"}]}"#,
        )
        .unwrap();
        assert_eq!(statistics.time_series[0].number_of_entries, 11);
        assert_eq!(
            serde_json::to_string(&statistics).unwrap(),
            r#"{"DocumentId":"users/1","TimeSeries":[{"Name":"heartrate","NumberOfEntries":11,"StartDate":"2023-08-20T21:30:00.0000000Z","EndDate":"2023-08-20T23:10:00.0000000Z"}]}"#
        );
    }
}
