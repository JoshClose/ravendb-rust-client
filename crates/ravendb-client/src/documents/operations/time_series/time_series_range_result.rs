//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesRangeResult.cs` (the plain
//! `TimeSeriesRangeResult`; the typed `TimeSeriesRangeResult<TValues>` is
//! `TypedTimeSeriesRangeResult` in `typed.rs`).

use super::TimeSeriesEntry;
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// .NET's `DateTime.MinValue`: `0001-01-01T00:00:00`.
pub(crate) fn date_time_min_value() -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(1, 1, 1)
        .and_then(|d| d.and_hms_opt(0, 0, 0))
        .map(|d| d.and_utc())
        .unwrap_or(DateTime::<Utc>::MIN_UTC)
}

/// .NET's `DateTime.MaxValue`: `9999-12-31T23:59:59.9999999`.
pub(crate) fn date_time_max_value() -> DateTime<Utc> {
    NaiveDate::from_ymd_opt(9999, 12, 31)
        .and_then(|d| d.and_hms_nano_opt(23, 59, 59, 999_999_900))
        .map(|d| d.and_utc())
        .unwrap_or(DateTime::<Utc>::MAX_UTC)
}

fn optional_date<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<DateTime<Utc>>, D::Error> {
    crate::serde::date_time::option::deserialize(deserializer)
}

/// `From`: missing, `null` and `DateTime.MinValue` read as `DateTime.MinValue`.
fn from_or_min<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime<Utc>, D::Error> {
    Ok(optional_date(deserializer)?.unwrap_or_else(date_time_min_value))
}

/// `To`: missing, `null` and `DateTime.MinValue` (C#'s `default`) read as `DateTime.MaxValue`.
fn to_or_max<'de, D: Deserializer<'de>>(deserializer: D) -> Result<DateTime<Utc>, D::Error> {
    Ok(optional_date(deserializer)?
        .filter(|to| *to != date_time_min_value())
        .unwrap_or_else(date_time_max_value))
}

/// Port of `TimeSeriesRangeResult`: the entries of one time series in a range.
///
/// Like C#'s `SetMinMaxDateTime`, a range without a start reads as starting at .NET's
/// `DateTime.MinValue` (`0001-01-01T00:00:00Z`) and one without an end as ending at
/// `DateTime.MaxValue` (`9999-12-31T23:59:59.9999999Z`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesRangeResult {
    /// Port of `From`.
    #[serde(
        serialize_with = "crate::serde::date_time::serialize",
        deserialize_with = "from_or_min",
        default = "date_time_min_value"
    )]
    pub from: DateTime<Utc>,
    /// Port of `To`.
    #[serde(
        serialize_with = "crate::serde::date_time::serialize",
        deserialize_with = "to_or_max",
        default = "date_time_max_value"
    )]
    pub to: DateTime<Utc>,
    /// Port of `Entries`.
    #[serde(default, deserialize_with = "null_as_empty")]
    pub entries: Vec<TimeSeriesEntry>,
    /// Port of `TotalResults`: the number of entries in the whole range, when the server
    /// counted them (it does when the range covers the whole time series).
    #[serde(default)]
    pub total_results: Option<i64>,
    /// Port of `Includes`: the included document or tag documents, as JSON, when the request
    /// asked for them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub includes: Option<Value>,
    /// Port of the internal `Hash`, which the session's cache uses.
    #[serde(default, skip_serializing)]
    pub(crate) hash: Option<String>,
}

fn null_as_empty<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<TimeSeriesEntry>, D::Error> {
    Ok(Option::<Vec<TimeSeriesEntry>>::deserialize(deserializer)?.unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_and_max_values_match_dotnet() {
        assert_eq!(
            crate::serde::format_date_time(&date_time_min_value()),
            "0001-01-01T00:00:00.0000000Z"
        );
        assert_eq!(
            crate::serde::format_date_time(&date_time_max_value()),
            "9999-12-31T23:59:59.9999999Z"
        );
    }

    #[test]
    fn missing_ends_read_as_min_and_max() {
        let result: TimeSeriesRangeResult = serde_json::from_str(
            r#"{"From":null,"Entries":[{"Timestamp":"2024-01-02T00:00:00.0000000Z","Tag":null,"Values":[1.0],"IsRollup":false}],"TotalResults":1,"Includes":{"users/1":{"Name":"x"}},"Hash":"abc"}"#,
        )
        .unwrap();
        assert_eq!(result.from, date_time_min_value());
        assert_eq!(result.to, date_time_max_value());
        assert_eq!(result.entries.len(), 1);
        assert_eq!(result.total_results, Some(1));
        assert_eq!(result.includes.unwrap()["users/1"]["Name"], "x");
        assert_eq!(result.hash.as_deref(), Some("abc"));

        let result: TimeSeriesRangeResult = serde_json::from_str(
            r#"{"From":"2024-01-02T00:00:00.0000000Z","To":"0001-01-01T00:00:00.0000000","Entries":null}"#,
        )
        .unwrap();
        assert_eq!(
            crate::serde::format_date_time(&result.from),
            "2024-01-02T00:00:00.0000000Z"
        );
        assert_eq!(result.to, date_time_max_value());
        assert!(result.entries.is_empty());
        assert_eq!(result.total_results, None);
    }
}
