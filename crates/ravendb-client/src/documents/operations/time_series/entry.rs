//! Port of the plain `TimeSeriesEntry` of
//! `Raven.Client/Documents/Session/TimeSeries/TimeSeriesEntry.cs`. The typed
//! `TimeSeriesEntry<T>`, `TimeSeriesRollupEntry<T>`, `TimeSeriesValuesHelper` and
//! `TimeSeriesValueAttribute` belong to the session and aren't ported yet.

use crate::exceptions::{Error, Result};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;

/// Port of `TimeSeriesEntry`: one entry of a time series, its timestamp, values and tag.
///
/// The entries of a rollup time series (`name@policy`) have six values per value of the raw
/// series (first, last, min, max, sum, count) and [`is_rollup`](Self::is_rollup) set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesEntry {
    /// Port of `Timestamp`: when the values were recorded.
    #[serde(with = "crate::serde::date_time")]
    pub timestamp: DateTime<Utc>,
    /// Port of `Tag`: optional text about the entry, such as its source.
    #[serde(default)]
    pub tag: Option<String>,
    /// Port of `Values`.
    #[serde(default)]
    pub values: Vec<f64>,
    /// Port of `IsRollup`: the entry belongs to a rollup time series.
    #[serde(default)]
    pub is_rollup: bool,
    /// Port of `NodeValues`: for incremental time series read with full results, the
    /// values each database contributed, by database id.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub node_values: Option<HashMap<String, Vec<f64>>>,
}

impl TimeSeriesEntry {
    /// An entry at `timestamp` with `values` and no tag.
    pub fn new(timestamp: DateTime<Utc>, values: impl Into<Vec<f64>>) -> Self {
        Self {
            timestamp,
            tag: None,
            values: values.into(),
            is_rollup: false,
            node_values: None,
        }
    }

    /// Sets the tag.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Port of the `Value` getter: the only value. Fails unless the entry has exactly one
    /// value.
    pub fn value(&self) -> Result<f64> {
        match self.values.as_slice() {
            [value] => Ok(*value),
            _ => Err(more_than_one_value()),
        }
    }

    /// Port of the `Value` setter: replaces the only value. Fails unless the entry has
    /// exactly one value.
    pub fn set_value(&mut self, value: f64) -> Result<()> {
        match self.values.as_mut_slice() {
            [only] => {
                *only = value;
                Ok(())
            }
            _ => Err(more_than_one_value()),
        }
    }
}

fn more_than_one_value() -> Error {
    Error::invalid_operation("Entry has more than one value.")
}

/// Port of `ToString`: `[{Timestamp}] {Values} {Tag}`, with the values joined by `", "` and
/// the timestamp as .NET's invariant culture writes it (`MM/dd/yyyy HH:mm:ss`).
impl fmt::Display for TimeSeriesEntry {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let values = self
            .values
            .iter()
            .map(f64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        write!(
            f,
            "[{}] {values} {}",
            self.timestamp.format("%m/%d/%Y %H:%M:%S"),
            self.tag.as_deref().unwrap_or_default()
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        crate::serde::parse_date_time(text).unwrap()
    }

    #[test]
    fn reads_and_writes_entries() {
        let entry: TimeSeriesEntry = serde_json::from_str(
            r#"{"Timestamp":"2024-01-02T03:04:05.1230000Z","Tag":"watches/fitbit","Values":[59.0,60.5],"IsRollup":false,"Unknown":1}"#,
        )
        .unwrap();
        assert_eq!(entry.timestamp, at("2024-01-02T03:04:05.123Z"));
        assert_eq!(entry.tag.as_deref(), Some("watches/fitbit"));
        assert_eq!(entry.values, [59.0, 60.5]);
        assert!(!entry.is_rollup);
        assert_eq!(entry.node_values, None);
        assert_eq!(
            serde_json::to_string(&entry).unwrap(),
            r#"{"Timestamp":"2024-01-02T03:04:05.1230000Z","Tag":"watches/fitbit","Values":[59.0,60.5],"IsRollup":false}"#
        );

        let entry: TimeSeriesEntry = serde_json::from_str(
            r#"{"Timestamp":"2024-01-02T00:00:00.0000000Z","Tag":null,"Values":[0.0],"IsRollup":false,"NodeValues":{"A:1":[1.0],"B:2":[-1.0]}}"#,
        )
        .unwrap();
        assert_eq!(entry.node_values.unwrap()["B:2"], [-1.0]);
    }

    #[test]
    fn value_needs_exactly_one_value() {
        let mut entry = TimeSeriesEntry::new(at("2024-01-02T00:00:00Z"), [59.0]);
        assert_eq!(entry.value().unwrap(), 59.0);
        entry.set_value(61.0).unwrap();
        assert_eq!(entry.values, [61.0]);

        let mut entry = TimeSeriesEntry::new(at("2024-01-02T00:00:00Z"), [1.0, 2.0]);
        let error = entry.value().unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
        assert!(error.to_string().contains("Entry has more than one value."));
        assert!(entry.set_value(3.0).is_err());
        assert!(
            TimeSeriesEntry::new(at("2024-01-02T00:00:00Z"), Vec::new())
                .value()
                .is_err()
        );
    }

    #[test]
    fn displays_like_csharp() {
        let entry = TimeSeriesEntry::new(at("2024-01-02T03:04:05Z"), [59.0, 60.5])
            .with_tag("watches/fitbit");
        assert_eq!(
            entry.to_string(),
            "[01/02/2024 03:04:05] 59, 60.5 watches/fitbit"
        );
        let entry = TimeSeriesEntry::new(at("2024-01-02T03:04:05Z"), [1.0]);
        assert_eq!(entry.to_string(), "[01/02/2024 03:04:05] 1 ");
    }
}
