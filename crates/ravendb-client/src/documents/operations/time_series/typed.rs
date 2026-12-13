//! Port of the typed parts of `Raven.Client/Documents/Session/TimeSeries/TimeSeriesEntry.cs`
//! (`TimeSeriesEntry<T>`, `TimeSeriesRollupEntry<TValues>`, `TimeSeriesValueAttribute`,
//! `TimeSeriesValuesHelper`, `RollupExtensions`) and of the typed
//! `TimeSeriesRangeResult<TValues>` (ADR-0010).
//!
//! C# maps the members of a class marked `[TimeSeriesValue(index)]` to the values of an
//! entry by reflection. Here a type implements [`TimeSeriesValues`], usually with
//! `#[derive(TimeSeriesValues)]`, which checks at compile time what C# checks when the
//! mapping is first used (only `f64` members, unique indexes, consecutive from 0).

use super::{TimeSeriesEntry, TimeSeriesRangeResult};
use crate::exceptions::{Error, Result};
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::collections::HashMap;

/// Port of `TimeSeriesValueAttribute` and `TimeSeriesValuesHelper`: a type whose fields are
/// the values of a time-series entry, for the typed time-series APIs
/// ([`DocumentSession::typed_time_series_for`](crate::DocumentSession::typed_time_series_for),
/// [`GetTimeSeriesOperation::typed`](super::GetTimeSeriesOperation::typed),
/// [`TimeSeriesOperations::register_type`](crate::documents::time_series::TimeSeriesOperations::register_type)).
///
/// Derive it: each `f64` field marked `#[time_series_value(index)]` is the value at `index`
/// (indexes start at 0 and have no gaps); `#[time_series_value(index, name = "…")]` names the
/// value (the field name in PascalCase by default). Other fields keep their `Default` value
/// when an entry is read.
///
/// ```
/// use ravendb_client::TimeSeriesValues;
///
/// #[derive(Debug, Default, PartialEq, TimeSeriesValues)]
/// struct StockPrice {
///     #[time_series_value(0)]
///     open: f64,
///     #[time_series_value(1)]
///     close: f64,
///     #[time_series_value(2, name = "Volume")]
///     traded: f64,
/// }
///
/// assert_eq!(StockPrice::value_names(), ["Open", "Close", "Volume"]);
/// let price = StockPrice { open: 1.0, close: 2.0, traded: 300.0 };
/// assert_eq!(price.to_values(), [1.0, 2.0, 300.0]);
/// assert_eq!(StockPrice::from_values(&[1.0, 2.0, 300.0]), price);
/// // Missing values read as NaN.
/// assert!(StockPrice::from_values(&[1.0]).close.is_nan());
/// ```
///
/// The derive rejects what C#'s `TimeSeriesValuesHelper` rejects when it builds the mapping:
///
/// ```compile_fail
/// #[derive(Default, ravendb_client::TimeSeriesValues)]
/// struct NotADouble {
///     #[time_series_value(0)]
///     count: i32,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(Default, ravendb_client::TimeSeriesValues)]
/// struct SameIndex {
///     #[time_series_value(0)]
///     low: f64,
///     #[time_series_value(0)]
///     high: f64,
/// }
/// ```
///
/// ```compile_fail
/// #[derive(Default, ravendb_client::TimeSeriesValues)]
/// struct Gap {
///     #[time_series_value(0)]
///     low: f64,
///     #[time_series_value(2)]
///     high: f64,
/// }
/// ```
pub trait TimeSeriesValues: Sized {
    /// The names of the values, in index order (C#'s member names, sent by
    /// [`register_type`](crate::documents::time_series::TimeSeriesOperations::register_type)).
    fn value_names() -> &'static [&'static str];

    /// Port of `TimeSeriesValuesHelper.GetValues`: the values, in index order.
    fn to_values(&self) -> Vec<f64>;

    /// Port of `TimeSeriesValuesHelper.SetMembers`: a value from the values of an entry;
    /// values the entry doesn't have read as `NaN`.
    fn from_values(values: &[f64]) -> Self;

    /// Port of `SetMembers(values, asRollup: true)`: a value from the values of a rollup
    /// entry, taking the first of each value's six aggregations.
    fn from_rollup_values(values: &[f64]) -> Self {
        let firsts: Vec<f64> = (0..Self::value_names().len())
            .map(|index| values.get(index * 6).copied().unwrap_or(f64::NAN))
            .collect();
        Self::from_values(&firsts)
    }
}

/// An entry type the time-series reads can return: [`TimeSeriesEntry`],
/// [`TypedTimeSeriesEntry<V>`] or [`TimeSeriesRollupEntry<V>`] (C#'s `TValues :
/// TimeSeriesEntry` of `GetTimeSeriesOperation<TValues>`).
pub trait TimeSeriesEntryType: Sized {
    /// The entry, read from the plain entry the server returned.
    fn from_entry(entry: TimeSeriesEntry) -> Result<Self>;
}

impl TimeSeriesEntryType for TimeSeriesEntry {
    fn from_entry(entry: TimeSeriesEntry) -> Result<Self> {
        Ok(entry)
    }
}

/// Port of `TimeSeriesEntry<T>`: an entry whose values are read into a `V`
/// ([`value`](Self::value)).
///
/// Named `TypedTimeSeriesEntry` because Rust can't have both the plain
/// [`TimeSeriesEntry`] and a generic type of the same name in one module (ADR-0010).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TypedTimeSeriesEntry<V> {
    /// Port of `Timestamp`.
    pub timestamp: DateTime<Utc>,
    /// Port of `Tag`.
    pub tag: Option<String>,
    /// Port of `Values`: the values as stored.
    pub values: Vec<f64>,
    /// Port of `IsRollup`.
    pub is_rollup: bool,
    /// Port of `NodeValues`: for incremental time series read with full results, the values
    /// each database contributed.
    pub node_values: Option<HashMap<String, Vec<f64>>>,
    /// Port of `Value`: the values as a `V`.
    pub value: V,
}

impl<V: TimeSeriesValues> TypedTimeSeriesEntry<V> {
    /// An entry at `timestamp` with `value` and no tag.
    pub fn new(timestamp: DateTime<Utc>, value: V) -> Self {
        Self {
            timestamp,
            tag: None,
            values: value.to_values(),
            is_rollup: false,
            node_values: None,
            value,
        }
    }

    /// Sets the tag.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Port of `RollupExtensions.AsRollupEntry`: the entry as a rollup entry. Fails unless it
    /// is one.
    pub fn as_rollup_entry(&self) -> Result<TimeSeriesRollupEntry<V>> {
        if !self.is_rollup {
            return Err(Error::invalid_operation("Not a rolled up entry."));
        }
        Ok(TimeSeriesRollupEntry {
            timestamp: self.timestamp,
            tag: self.tag.clone(),
            values: self.values.clone(),
            is_rollup: true,
            _type: std::marker::PhantomData,
        })
    }
}

impl<V: TimeSeriesValues> TimeSeriesEntryType for TypedTimeSeriesEntry<V> {
    /// Port of `PostDeserialization`: `Value = SetMembers(Values, IsRollup)`.
    fn from_entry(entry: TimeSeriesEntry) -> Result<Self> {
        let value = if entry.is_rollup {
            V::from_rollup_values(&entry.values)
        } else {
            V::from_values(&entry.values)
        };
        Ok(Self {
            timestamp: entry.timestamp,
            tag: entry.tag,
            values: entry.values,
            is_rollup: entry.is_rollup,
            node_values: entry.node_values,
            value,
        })
    }
}

/// Reads the entry as the server writes a plain one (in a time-series query result or a
/// stream), then its values into a `V`.
impl<'de, V: TimeSeriesValues> serde::Deserialize<'de> for TypedTimeSeriesEntry<V> {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let entry = TimeSeriesEntry::deserialize(deserializer)?;
        Self::from_entry(entry).map_err(serde::de::Error::custom)
    }
}

/// The position of an aggregation in the six values a rollup keeps per value (C#'s
/// `AggregationType`; the order matters).
#[derive(Debug, Clone, Copy)]
enum Aggregation {
    First = 0,
    Last = 1,
    Min = 2,
    Max = 3,
    Sum = 4,
    Count = 5,
}

/// Port of `TimeSeriesRollupEntry<TValues>`: an entry of a rollup time series
/// (`name@policy`), which keeps six aggregations of each value of the raw series: first,
/// last, min, max, sum and count.
///
/// ```
/// use ravendb_client::TimeSeriesValues;
/// use ravendb_client::documents::operations::time_series::TimeSeriesRollupEntry;
///
/// #[derive(Debug, Default, PartialEq, TimeSeriesValues)]
/// struct Price {
///     #[time_series_value(0)]
///     close: f64,
/// }
///
/// let mut entry = TimeSeriesRollupEntry::<Price>::new("2024-01-01T00:00:00Z".parse().unwrap());
/// entry.set_max(&Price { close: 10.0 });
/// entry.set_sum(&Price { close: 30.0 });
/// entry.set_count(&Price { close: 4.0 });
/// assert_eq!(entry.max().close, 10.0);
/// assert_eq!(entry.average().close, 7.5);
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TimeSeriesRollupEntry<V> {
    /// Port of `Timestamp`.
    pub timestamp: DateTime<Utc>,
    /// Port of `Tag`.
    pub tag: Option<String>,
    /// Port of `Values`: six per value of `V`, value by value (`[first0, last0, min0, max0,
    /// sum0, count0, first1, …]`).
    pub values: Vec<f64>,
    /// Port of `IsRollup`: always `true`.
    pub is_rollup: bool,
    _type: std::marker::PhantomData<fn() -> V>,
}

impl<V: TimeSeriesValues> TimeSeriesRollupEntry<V> {
    /// Port of `TimeSeriesRollupEntry(timestamp)`: a rollup entry with every aggregation 0.
    pub fn new(timestamp: DateTime<Utc>) -> Self {
        Self {
            timestamp,
            tag: None,
            values: vec![0.0; V::value_names().len() * 6],
            is_rollup: true,
            _type: std::marker::PhantomData,
        }
    }

    fn dimension(&self) -> usize {
        self.values.len() / 6
    }

    /// Port of `Build2DArray`: one aggregation of every value.
    fn aggregation(&self, aggregation: Aggregation) -> Vec<f64> {
        (0..self.dimension())
            .map(|value| self.values[value * 6 + aggregation as usize])
            .collect()
    }

    fn get(&self, aggregation: Aggregation) -> V {
        V::from_values(&self.aggregation(aggregation))
    }

    /// Port of `SetInternal`: writes `value` as one aggregation of every value.
    fn set(&mut self, aggregation: Aggregation, value: &V) {
        let values = value.to_values();
        let needed = values.len() * 6;
        if self.values.len() < needed {
            self.values.resize(needed, 0.0);
        }
        for (index, value) in values.into_iter().enumerate() {
            self.values[index * 6 + aggregation as usize] = value;
        }
    }

    /// Port of `First`.
    pub fn first(&self) -> V {
        self.get(Aggregation::First)
    }

    /// Port of `Last`.
    pub fn last(&self) -> V {
        self.get(Aggregation::Last)
    }

    /// Port of `Min`.
    pub fn min(&self) -> V {
        self.get(Aggregation::Min)
    }

    /// Port of `Max`.
    pub fn max(&self) -> V {
        self.get(Aggregation::Max)
    }

    /// Port of `Sum`.
    pub fn sum(&self) -> V {
        self.get(Aggregation::Sum)
    }

    /// Port of `Count`.
    pub fn count(&self) -> V {
        self.get(Aggregation::Count)
    }

    /// Port of `Average`: sum divided by count, `NaN` where the count is 0 (or not a normal
    /// number).
    pub fn average(&self) -> V {
        let sums = self.aggregation(Aggregation::Sum);
        let counts = self.aggregation(Aggregation::Count);
        let averages: Vec<f64> = sums
            .iter()
            .zip(&counts)
            .map(|(sum, count)| {
                if count.is_normal() {
                    sum / count
                } else {
                    f64::NAN
                }
            })
            .collect();
        V::from_values(&averages)
    }

    /// Port of the `First` setter.
    pub fn set_first(&mut self, value: &V) {
        self.set(Aggregation::First, value);
    }

    /// Port of the `Last` setter.
    pub fn set_last(&mut self, value: &V) {
        self.set(Aggregation::Last, value);
    }

    /// Port of the `Min` setter.
    pub fn set_min(&mut self, value: &V) {
        self.set(Aggregation::Min, value);
    }

    /// Port of the `Max` setter.
    pub fn set_max(&mut self, value: &V) {
        self.set(Aggregation::Max, value);
    }

    /// Port of the `Sum` setter.
    pub fn set_sum(&mut self, value: &V) {
        self.set(Aggregation::Sum, value);
    }

    /// Port of the `Count` setter.
    pub fn set_count(&mut self, value: &V) {
        self.set(Aggregation::Count, value);
    }

    /// Sets the tag.
    pub fn with_tag(mut self, tag: impl Into<String>) -> Self {
        self.tag = Some(tag.into());
        self
    }

    /// Port of the explicit conversion to `TimeSeriesEntry<TValues>`: an entry with the
    /// first aggregation of each value.
    pub fn to_typed_entry(&self) -> TypedTimeSeriesEntry<V> {
        TypedTimeSeriesEntry::new(self.timestamp, self.first())
    }
}

impl<V: TimeSeriesValues> TimeSeriesEntryType for TimeSeriesRollupEntry<V> {
    /// Port of `PostDeserialization` (`Build2DArray`): fails unless the entry is a rollup.
    fn from_entry(entry: TimeSeriesEntry) -> Result<Self> {
        if !entry.is_rollup {
            return Err(Error::invalid_operation("Not a rollup entry."));
        }
        Ok(Self {
            timestamp: entry.timestamp,
            tag: entry.tag,
            values: entry.values,
            is_rollup: true,
            _type: std::marker::PhantomData,
        })
    }
}

/// Port of `TimeSeriesRangeResult<TValues>`: the entries of one time series in a range, as
/// `E` ([`TimeSeriesEntry`], [`TypedTimeSeriesEntry<V>`] or [`TimeSeriesRollupEntry<V>`]).
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TypedTimeSeriesRangeResult<E> {
    /// Port of `From`.
    pub from: DateTime<Utc>,
    /// Port of `To`.
    pub to: DateTime<Utc>,
    /// Port of `Entries`.
    pub entries: Vec<E>,
    /// Port of `TotalResults`.
    pub total_results: Option<i64>,
    /// Port of `Includes`.
    pub includes: Option<Value>,
}

impl<E: TimeSeriesEntryType> TypedTimeSeriesRangeResult<E> {
    /// The typed range of a plain one.
    pub fn from_untyped(range: TimeSeriesRangeResult) -> Result<Self> {
        Ok(Self {
            from: range.from,
            to: range.to,
            entries: range
                .entries
                .into_iter()
                .map(E::from_entry)
                .collect::<Result<_>>()?,
            total_results: range.total_results,
            includes: range.includes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Debug, Default, PartialEq)]
    struct Measure {
        heart: f64,
        oxygen: f64,
    }

    impl TimeSeriesValues for Measure {
        fn value_names() -> &'static [&'static str] {
            &["Heart", "Oxygen"]
        }

        fn to_values(&self) -> Vec<f64> {
            vec![self.heart, self.oxygen]
        }

        fn from_values(values: &[f64]) -> Self {
            Self {
                heart: values.first().copied().unwrap_or(f64::NAN),
                oxygen: values.get(1).copied().unwrap_or(f64::NAN),
            }
        }
    }

    fn at() -> DateTime<Utc> {
        "2024-01-02T00:00:00Z".parse().unwrap()
    }

    #[test]
    fn typed_entries_read_their_values() {
        let entry = TimeSeriesEntry::new(at(), [60.0]).with_tag("watch");
        let typed = TypedTimeSeriesEntry::<Measure>::from_entry(entry).unwrap();
        assert_eq!(typed.value.heart, 60.0);
        assert!(typed.value.oxygen.is_nan());
        assert_eq!(typed.tag.as_deref(), Some("watch"));
        assert!(typed.as_rollup_entry().is_err());

        let entry = TypedTimeSeriesEntry::new(
            at(),
            Measure {
                heart: 1.0,
                oxygen: 2.0,
            },
        );
        assert_eq!(entry.values, [1.0, 2.0]);
    }

    #[test]
    fn rollup_entries_split_the_aggregations() {
        let mut values = Vec::new();
        for value in 0..2 {
            for aggregation in 0..6 {
                values.push(f64::from(value * 10 + aggregation));
            }
        }
        let mut entry = TimeSeriesEntry::new(at(), values);
        entry.is_rollup = true;
        let typed = TypedTimeSeriesEntry::<Measure>::from_entry(entry.clone()).unwrap();
        // A typed read of a rollup takes the first aggregation.
        assert_eq!(
            typed.value,
            Measure {
                heart: 0.0,
                oxygen: 10.0
            }
        );
        let rollup = TimeSeriesRollupEntry::<Measure>::from_entry(entry).unwrap();
        assert_eq!(
            rollup.first(),
            Measure {
                heart: 0.0,
                oxygen: 10.0
            }
        );
        assert_eq!(rollup.last().heart, 1.0);
        assert_eq!(rollup.min().heart, 2.0);
        assert_eq!(rollup.max().oxygen, 13.0);
        assert_eq!(rollup.sum().heart, 4.0);
        assert_eq!(rollup.count().oxygen, 15.0);
        assert_eq!(rollup.average().heart, 4.0 / 5.0);

        assert!(
            TimeSeriesRollupEntry::<Measure>::from_entry(TimeSeriesEntry::new(at(), [1.0]))
                .is_err()
        );
    }

    #[test]
    fn rollup_setters_write_the_aggregations() {
        let mut entry = TimeSeriesRollupEntry::<Measure>::new(at());
        assert_eq!(entry.values.len(), 12);
        entry.set_count(&Measure {
            heart: 0.0,
            oxygen: 2.0,
        });
        entry.set_sum(&Measure {
            heart: 5.0,
            oxygen: 8.0,
        });
        assert!(entry.average().heart.is_nan());
        assert_eq!(entry.average().oxygen, 4.0);
        assert_eq!(entry.values[4], 5.0);
        assert_eq!(entry.values[11], 2.0);
        let typed = entry.to_typed_entry();
        assert_eq!(typed.value.heart, 0.0);
    }
}
