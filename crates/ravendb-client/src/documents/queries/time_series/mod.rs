//! Port of `Raven.Client/Documents/Queries/TimeSeries`: the results of time-series queries
//! (`TimeSeriesAggregation.cs`) and the aggregation options
//! (`TimeSeriesAggregationOptions.cs`).
//!
//! Select a time-series query with
//! [`DocumentQuery::select_time_series`](crate::documents::session::DocumentQuery::select_time_series)
//! (C#'s `SelectTimeSeries(b => b.Raw<T>(…))`) and read its results as
//! [`TimeSeriesRawResult`] or [`TimeSeriesAggregationResult`]. C#'s LINQ time-series builder
//! (`TimeSeriesQueryBuilder.From/Between/Where…`, `TimeSeriesQueryVisitor`) isn't ported;
//! the typed results (`TimeSeriesRawResult<T>`, `TimeSeriesAggregationResult<T>`) come with
//! the session's typed time series.

use crate::documents::operations::time_series::TimeSeriesEntry;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// .NET's `DateTime.MinValue`, which C# gives a range without a start.
fn min_value() -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(1, 1, 1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map_or(DateTime::<Utc>::MIN_UTC, |d| d.and_utc())
}

/// .NET's `DateTime.MaxValue`, which C# gives a range without an end.
fn max_value() -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(9999, 12, 31)
        .and_then(|d| d.and_hms_nano_opt(23, 59, 59, 999_999_900))
        .map_or(DateTime::<Utc>::MAX_UTC, |d| d.and_utc())
}

/// A `long` the server may write as a whole floating-point number (`2.0`).
fn lenient_i64<'de, D: Deserializer<'de>>(deserializer: D) -> Result<i64, D::Error> {
    let value = f64::deserialize(deserializer)?;
    // Counts are whole numbers well inside the range of `i64`.
    #[allow(clippy::cast_possible_truncation)]
    Ok(value as i64)
}

fn lenient_i64s<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<i64>>, D::Error> {
    #[allow(clippy::cast_possible_truncation)]
    Ok(Option::<Vec<f64>>::deserialize(deserializer)?
        .map(|values| values.into_iter().map(|v| v as i64).collect()))
}

fn from_or_min<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime<Utc>, D::Error> {
    Ok(crate::serde::date_time::option::deserialize(deserializer)?.unwrap_or_else(min_value))
}

fn to_or_max<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime<Utc>, D::Error> {
    Ok(crate::serde::date_time::option::deserialize(deserializer)?.unwrap_or_else(max_value))
}

/// Port of `TimeSeriesRawResult`: the entries a time-series query selected
/// (`from Heartrate between …` without `group by`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesRawResult {
    /// Port of `TimeSeriesQueryResult.Count`: the number of entries.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub count: i64,
    /// Port of `Results`.
    #[serde(default)]
    pub results: Vec<TimeSeriesEntry>,
}

/// Port of `TimeSeriesAggregationResult`: the ranges of an aggregating time-series query
/// (`group by '1 day' select max()`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesAggregationResult {
    /// Port of `TimeSeriesQueryResult.Count`: the number of entries aggregated.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub count: i64,
    /// Port of `Results`.
    #[serde(default)]
    pub results: Vec<TimeSeriesRangeAggregation>,
}

/// Port of `TimeSeriesRangeAggregation`: one range of an aggregation, with a value per
/// time-series value for each selected aggregation (`None` when not selected).
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesRangeAggregation {
    /// Port of `Count`.
    #[serde(default, deserialize_with = "lenient_i64s")]
    pub count: Option<Vec<i64>>,
    /// Port of `Max`.
    #[serde(default)]
    pub max: Option<Vec<f64>>,
    /// Port of `Min`.
    #[serde(default)]
    pub min: Option<Vec<f64>>,
    /// Port of `Last`.
    #[serde(default)]
    pub last: Option<Vec<f64>>,
    /// Port of `First`.
    #[serde(default)]
    pub first: Option<Vec<f64>>,
    /// Port of `Average`.
    #[serde(default)]
    pub average: Option<Vec<f64>>,
    /// Port of `Sum`.
    #[serde(default)]
    pub sum: Option<Vec<f64>>,
    /// Port of `Percentile`.
    #[serde(default)]
    pub percentile: Option<Vec<f64>>,
    /// Port of `Slope`.
    #[serde(default)]
    pub slope: Option<Vec<f64>>,
    /// Port of `StandardDeviation`.
    #[serde(default)]
    pub standard_deviation: Option<Vec<f64>>,
    /// Port of `From`: .NET's `DateTime.MinValue` (year 1) when the range has no start.
    #[serde(default = "min_value", deserialize_with = "from_or_min")]
    pub from: DateTime<Utc>,
    /// Port of `To`: .NET's `DateTime.MaxValue` (year 9999) when the range has no end.
    #[serde(default = "max_value", deserialize_with = "to_or_max")]
    pub to: DateTime<Utc>,
    /// Port of `Key`: the group key, for queries grouped by tag or another value.
    #[serde(default)]
    pub key: Option<Value>,
}

crate::documents::indexes::server_enum! {
    /// Port of `AggregationType`: an aggregation of a time-series query, in the order the
    /// server stores them in rolled-up entries.
    pub enum AggregationType {
        /// `first()`.
        First,
        /// `last()`.
        Last,
        /// `min()`.
        Min,
        /// `max()`.
        Max,
        /// `sum()`.
        Sum,
        /// `count()`.
        Count,
        /// `avg()`.
        Average,
        /// `percentile()`.
        Percentile,
        /// `slope()`.
        Slope,
        /// `stddev()`.
        StandardDeviation,
    }
}

crate::documents::indexes::server_enum! {
    /// Port of `InterpolationType`: how a grouped time-series query fills empty ranges.
    pub enum InterpolationType {
        /// No interpolation.
        None,
        /// Linear interpolation between the neighbors.
        Linear,
        /// The nearest neighbor's value.
        Nearest,
        /// The previous value.
        Last,
        /// The next value.
        Next,
    }
}

/// Port of `TimeSeriesAggregationOptions`: the options of an aggregating time-series query,
/// passed as a query parameter (`with interpolation(…)` in RQL).
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesAggregationOptions {
    /// Port of `Interpolation`.
    pub interpolation: Option<InterpolationType>,
}

impl TimeSeriesAggregationOptions {
    /// Options with `interpolation`.
    pub fn interpolation(interpolation: InterpolationType) -> Self {
        Self {
            interpolation: Some(interpolation),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_aggregation_results() {
        let result: TimeSeriesAggregationResult = serde_json::from_value(json!({
            "Count": 4,
            "Results": [{
                "From": "2024-01-01T00:00:00.0000000Z",
                "To": "2024-01-02T00:00:00.0000000Z",
                "Count": [2.0],
                "Max": [80.0],
                "Key": "watch",
                "Unknown": 1
            }, {
                "From": null,
                "Min": [60.0]
            }]
        }))
        .unwrap();
        assert_eq!(result.count, 4);
        let first = &result.results[0];
        assert_eq!(first.count.as_deref(), Some(&[2][..]));
        assert_eq!(first.max.as_deref(), Some(&[80.0][..]));
        assert_eq!(first.key, Some(json!("watch")));
        assert_eq!(first.from.to_rfc3339(), "2024-01-01T00:00:00+00:00");
        let second = &result.results[1];
        assert_eq!(second.from, min_value());
        assert_eq!(second.to, max_value());
        assert!(second.max.is_none());
    }

    #[test]
    fn reads_raw_results() {
        let result: TimeSeriesRawResult = serde_json::from_value(json!({
            "Count": 1,
            "Results": [{
                "Timestamp": "2024-01-01T00:00:00.0000000Z",
                "Tag": "watch",
                "Values": [70.0],
                "IsRollup": false
            }]
        }))
        .unwrap();
        assert_eq!(result.count, 1);
        assert_eq!(result.results[0].values, [70.0]);
        assert_eq!(result.results[0].tag.as_deref(), Some("watch"));
    }

    #[test]
    fn options_serialize_like_csharp() {
        assert_eq!(
            serde_json::to_value(TimeSeriesAggregationOptions::interpolation(
                InterpolationType::Linear
            ))
            .unwrap(),
            json!({ "Interpolation": "Linear" })
        );
    }
}
