//! Port of `Raven.Client/Documents/Operations/TimeSeries/TimeSeriesRange.cs`:
//! `TimeSeriesRange`, `TimeSeriesTimeRange`, `TimeSeriesCountRange`, `AbstractTimeSeriesRange`
//! and `TimeSeriesRangeType`.

use crate::util::TimeValue;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

/// Port of `TimeSeriesRange`: the entries of one time series between two timestamps (both
/// inclusive and optional).
///
/// It is written as C#'s Newtonsoft serializer writes it, `From` and `To` before `Name`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesRange {
    /// Port of `From`: `None` starts at the first entry.
    #[serde(with = "crate::serde::date_time::option", default)]
    pub from: Option<DateTime<Utc>>,
    /// Port of `To`: `None` ends at the last entry.
    #[serde(with = "crate::serde::date_time::option", default)]
    pub to: Option<DateTime<Utc>>,
    /// Port of `Name`: the time series.
    #[serde(default)]
    pub name: String,
}

impl TimeSeriesRange {
    /// Every entry of the time series `name`.
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            from: None,
            to: None,
            name: name.into(),
        }
    }

    /// Starts the range at `from` (inclusive).
    pub fn from(mut self, from: DateTime<Utc>) -> Self {
        self.from = Some(from);
        self
    }

    /// Ends the range at `to` (inclusive).
    pub fn to(mut self, to: DateTime<Utc>) -> Self {
        self.to = Some(to);
        self
    }
}

/// Port of `TimeSeriesRangeType`: which end of the time series a time or count range
/// covers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[non_exhaustive]
pub enum TimeSeriesRangeType {
    /// `None`: no range type.
    #[default]
    None,
    /// `Last`: the last entries of the time series.
    Last,
}

impl TimeSeriesRangeType {
    /// The wire name.
    pub fn as_str(&self) -> &'static str {
        match self {
            TimeSeriesRangeType::None => "None",
            TimeSeriesRangeType::Last => "Last",
        }
    }
}

/// Port of `TimeSeriesTimeRange` (internal in C#, used by includes): the entries of a time
/// series within a time span of one end, such as the last 10 minutes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesTimeRange {
    /// Port of `Name`: the time series.
    pub name: String,
    /// Port of `Time`: the span.
    pub time: TimeValue,
    /// Port of `Type`: which end.
    #[serde(rename = "Type")]
    pub range_type: TimeSeriesRangeType,
}

impl TimeSeriesTimeRange {
    /// The entries of `name` within `time` of the end `range_type` names.
    pub fn new(name: impl Into<String>, time: TimeValue, range_type: TimeSeriesRangeType) -> Self {
        Self {
            name: name.into(),
            time,
            range_type,
        }
    }
}

/// Port of `TimeSeriesCountRange` (internal in C#, used by includes): a number of entries
/// at one end of a time series, such as the last 5.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct TimeSeriesCountRange {
    /// Port of `Name`: the time series.
    pub name: String,
    /// Port of `Count`: how many entries.
    pub count: i32,
    /// Port of `Type`: which end.
    #[serde(rename = "Type")]
    pub range_type: TimeSeriesRangeType,
}

impl TimeSeriesCountRange {
    /// `count` entries of `name` at the end `range_type` names.
    pub fn new(name: impl Into<String>, count: i32, range_type: TimeSeriesRangeType) -> Self {
        Self {
            name: name.into(),
            count,
            range_type,
        }
    }
}

/// Port of the abstract class `AbstractTimeSeriesRange`: any of the three kinds of range,
/// for APIs that take a mix of them (time-series includes).
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum AbstractTimeSeriesRange {
    /// A [`TimeSeriesRange`].
    Range(TimeSeriesRange),
    /// A [`TimeSeriesTimeRange`].
    Time(TimeSeriesTimeRange),
    /// A [`TimeSeriesCountRange`].
    Count(TimeSeriesCountRange),
}

impl AbstractTimeSeriesRange {
    /// Port of `Name`: the time series.
    pub fn name(&self) -> &str {
        match self {
            AbstractTimeSeriesRange::Range(range) => &range.name,
            AbstractTimeSeriesRange::Time(range) => &range.name,
            AbstractTimeSeriesRange::Count(range) => &range.name,
        }
    }
}

impl From<TimeSeriesRange> for AbstractTimeSeriesRange {
    fn from(range: TimeSeriesRange) -> Self {
        AbstractTimeSeriesRange::Range(range)
    }
}

impl From<TimeSeriesTimeRange> for AbstractTimeSeriesRange {
    fn from(range: TimeSeriesTimeRange) -> Self {
        AbstractTimeSeriesRange::Time(range)
    }
}

impl From<TimeSeriesCountRange> for AbstractTimeSeriesRange {
    fn from(range: TimeSeriesCountRange) -> Self {
        AbstractTimeSeriesRange::Count(range)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranges_have_names_and_serialize_like_newtonsoft() {
        let at = crate::serde::parse_date_time("2024-01-02T03:04:05Z").unwrap();
        let range = TimeSeriesRange::new("Heartrate").from(at);
        assert_eq!(
            serde_json::to_string(&range).unwrap(),
            r#"{"From":"2024-01-02T03:04:05.0000000Z","To":null,"Name":"Heartrate"}"#
        );
        let ranges: Vec<AbstractTimeSeriesRange> = vec![
            range.into(),
            TimeSeriesTimeRange::new(
                "BloodPressure",
                TimeValue::from_minutes(5),
                TimeSeriesRangeType::Last,
            )
            .into(),
            TimeSeriesCountRange::new("Temperature", 3, TimeSeriesRangeType::Last).into(),
        ];
        let names: Vec<_> = ranges.iter().map(AbstractTimeSeriesRange::name).collect();
        assert_eq!(names, ["Heartrate", "BloodPressure", "Temperature"]);
        assert_eq!(
            serde_json::to_string(&TimeSeriesCountRange::new(
                "Temperature",
                3,
                TimeSeriesRangeType::Last
            ))
            .unwrap(),
            r#"{"Name":"Temperature","Count":3,"Type":"Last"}"#
        );
        assert_eq!(TimeSeriesRangeType::Last.as_str(), "Last");
    }
}
