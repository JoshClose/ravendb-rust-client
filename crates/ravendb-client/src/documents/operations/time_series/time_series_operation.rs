//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesOperation.cs`
//! (`TimeSeriesOperation` and its nested `AppendOperation`, `DeleteOperation` and
//! `IncrementOperation`). The parsing helpers C# uses on the server side aren't ported.

use crate::exceptions::{Error, Result};
use chrono::{DateTime, Timelike, Utc};
use serde::ser::{SerializeMap, Serializer};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A .NET tick count (100 ns), the key C# sorts appends and increments by.
type Ticks = (i64, u32);

fn ticks(timestamp: &DateTime<Utc>) -> Ticks {
    (
        timestamp.timestamp(),
        timestamp.timestamp_subsec_nanos() / 100,
    )
}

/// Port of `EnsureMilliseconds`: drops what is below the millisecond.
fn ensure_milliseconds(timestamp: DateTime<Utc>) -> DateTime<Utc> {
    let nanos = timestamp.nanosecond();
    timestamp
        .with_nanosecond(nanos - nanos % 1_000_000)
        .unwrap_or(timestamp)
}

/// Port of `TimeSeriesOperation.AppendOperation`: one entry to append.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct AppendOperation {
    /// Port of `Timestamp`.
    #[serde(with = "crate::serde::date_time")]
    pub timestamp: DateTime<Utc>,
    /// Port of `Values`.
    pub values: Vec<f64>,
    /// Port of `Tag`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tag: Option<String>,
}

impl AppendOperation {
    /// An entry at `timestamp` with `values` and no tag.
    pub fn new(timestamp: DateTime<Utc>, values: impl Into<Vec<f64>>) -> Self {
        Self {
            timestamp,
            values: values.into(),
            tag: None,
        }
    }

    /// Sets the tag.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }
}

/// Port of `TimeSeriesOperation.DeleteOperation`: deletes the entries in a range (both ends
/// optional and inclusive).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct DeleteOperation {
    /// Port of `From`; `None` deletes from the first entry.
    #[serde(with = "crate::serde::date_time::option", default)]
    pub from: Option<DateTime<Utc>>,
    /// Port of `To`; `None` deletes to the last entry.
    #[serde(with = "crate::serde::date_time::option", default)]
    pub to: Option<DateTime<Utc>>,
}

impl DeleteOperation {
    /// Deletes the entries between `from` and `to`.
    pub fn new(from: Option<DateTime<Utc>>, to: Option<DateTime<Utc>>) -> Self {
        Self { from, to }
    }
}

/// Port of `TimeSeriesOperation.IncrementOperation`: adds to the values of an incremental
/// time series (names starting with `INC:`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct IncrementOperation {
    /// Port of `Timestamp`.
    #[serde(with = "crate::serde::date_time")]
    pub timestamp: DateTime<Utc>,
    /// Port of `Values`.
    pub values: Vec<f64>,
    /// Port of the internal `ValuesLength`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) values_length: Option<i32>,
}

impl IncrementOperation {
    /// Adds `values` at `timestamp`.
    pub fn new(timestamp: DateTime<Utc>, values: impl Into<Vec<f64>>) -> Self {
        Self {
            timestamp,
            values: values.into(),
            values_length: None,
        }
    }
}

/// Port of `TimeSeriesOperation`: appends, deletes and increments on one time series.
///
/// Appends are kept sorted by timestamp, truncated to the millisecond, and a later append at
/// the same timestamp replaces the earlier one; increments at the same timestamp are summed.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct TimeSeriesOperation {
    /// Port of `Name`.
    pub name: String,
    appends: Option<BTreeMap<Ticks, AppendOperation>>,
    deletes: Option<Vec<DeleteOperation>>,
    increments: Option<BTreeMap<Ticks, IncrementOperation>>,
}

impl TimeSeriesOperation {
    /// Operations on the time series `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Port of `Append`.
    pub fn append(&mut self, mut operation: AppendOperation) {
        operation.timestamp = ensure_milliseconds(operation.timestamp);
        self.appends
            .get_or_insert_with(BTreeMap::new)
            .insert(ticks(&operation.timestamp), operation);
    }

    /// Port of `Increment`. Fails if an earlier increment at the same timestamp has a
    /// different number of values.
    pub fn increment(&mut self, operation: IncrementOperation) -> Result<()> {
        let increments = self.increments.get_or_insert_with(BTreeMap::new);
        match increments.get_mut(&ticks(&operation.timestamp)) {
            Some(existing) => {
                if existing.values.len() != operation.values.len() {
                    return Err(Error::invalid_operation(format!(
                        "Previous increment to timestamp {} had different number of values {} vs. current with {}",
                        crate::serde::format_date_time(&operation.timestamp),
                        existing.values.len(),
                        operation.values.len()
                    )));
                }
                for (value, add) in existing.values.iter_mut().zip(&operation.values) {
                    *value += add;
                }
            }
            None => {
                increments.insert(ticks(&operation.timestamp), operation);
            }
        }
        Ok(())
    }

    /// Port of `Delete`.
    pub fn delete(&mut self, operation: DeleteOperation) {
        self.deletes.get_or_insert_with(Vec::new).push(operation);
    }

    /// The appends, sorted by timestamp.
    pub fn appends(&self) -> impl Iterator<Item = &AppendOperation> {
        self.appends.iter().flat_map(|a| a.values())
    }

    /// The deletes, in the order they were added.
    pub fn deletes(&self) -> impl Iterator<Item = &DeleteOperation> {
        self.deletes.iter().flatten()
    }

    /// The increments, sorted by timestamp.
    pub fn increments(&self) -> impl Iterator<Item = &IncrementOperation> {
        self.increments.iter().flat_map(|a| a.values())
    }
}

/// Port of `TimeSeriesOperation.ToJson`: `Appends`, `Deletes` and `Increments` are `null`
/// when empty.
impl Serialize for TimeSeriesOperation {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(4))?;
        map.serialize_entry("Name", &self.name)?;
        map.serialize_entry(
            "Appends",
            &self
                .appends
                .as_ref()
                .map(|a| a.values().collect::<Vec<_>>()),
        )?;
        map.serialize_entry("Deletes", &self.deletes)?;
        map.serialize_entry(
            "Increments",
            &self
                .increments
                .as_ref()
                .map(|a| a.values().collect::<Vec<_>>()),
        )?;
        map.end()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> DateTime<Utc> {
        crate::serde::parse_date_time(text).unwrap()
    }

    #[test]
    fn appends_are_sorted_truncated_and_deduplicated() {
        let mut operation = TimeSeriesOperation::new("Heartrate");
        operation.append(AppendOperation::new(at("2024-01-01T00:00:01Z"), [70.0]));
        operation.append(
            AppendOperation::new(at("2024-01-01T00:00:00.1234567Z"), [59.0, 60.5])
                .with_tag("watches/fitbit"),
        );
        operation.append(AppendOperation::new(at("2024-01-01T00:00:01Z"), [61.0]));
        operation.delete(DeleteOperation::new(Some(at("2024-01-01T00:00:00Z")), None));
        assert_eq!(
            serde_json::to_string(&operation).unwrap(),
            r#"{"Name":"Heartrate","Appends":[{"Timestamp":"2024-01-01T00:00:00.1230000Z","Values":[59.0,60.5],"Tag":"watches/fitbit"},{"Timestamp":"2024-01-01T00:00:01.0000000Z","Values":[61.0]}],"Deletes":[{"From":"2024-01-01T00:00:00.0000000Z","To":null}],"Increments":null}"#
        );
    }

    #[test]
    fn increments_at_one_timestamp_are_summed() {
        let mut operation = TimeSeriesOperation::new("INC:Downloads");
        operation
            .increment(IncrementOperation::new(at("2024-01-01T00:00:00Z"), [1.0]))
            .unwrap();
        operation
            .increment(IncrementOperation::new(at("2024-01-01T00:00:00Z"), [2.0]))
            .unwrap();
        assert_eq!(
            serde_json::to_string(&operation).unwrap(),
            r#"{"Name":"INC:Downloads","Appends":null,"Deletes":null,"Increments":[{"Timestamp":"2024-01-01T00:00:00.0000000Z","Values":[3.0]}]}"#
        );
        let error = operation
            .increment(IncrementOperation::new(
                at("2024-01-01T00:00:00Z"),
                [1.0, 2.0],
            ))
            .unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }));
    }
}
