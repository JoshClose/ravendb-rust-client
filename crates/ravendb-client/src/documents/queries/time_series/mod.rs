//! Port of `Raven.Client/Documents/Queries/TimeSeries`: the results of time-series queries
//! (`TimeSeriesAggregation.cs`) and the aggregation options
//! (`TimeSeriesAggregationOptions.cs`).
//!
//! Select a time-series query with
//! [`DocumentQuery::select_time_series`](crate::documents::session::DocumentQuery::select_time_series)
//! (C#'s `SelectTimeSeries(b => b.Raw<T>(…))`) and read its results as
//! [`TimeSeriesRawResult`] or [`TimeSeriesAggregationResult`], or as their typed forms
//! [`TypedTimeSeriesRawResult<V>`] and [`TypedTimeSeriesAggregationResult<V>`] (C#'s
//! `TimeSeriesRawResult<T>` and `TimeSeriesAggregationResult<T>`; named `Typed…` because Rust
//! can't have a plain and a generic type of one name, ADR-0010). C#'s LINQ time-series
//! builder (`TimeSeriesQueryBuilder.From/Between/Where…`, `TimeSeriesQueryVisitor`) isn't
//! ported.
//!
//! The four result types implement [`TimeSeriesQueryStreamResult`], so a query that selects
//! one can also be streamed entry by entry with
//! [`DocumentQuery::stream_time_series`](crate::documents::session::DocumentQuery::stream_time_series)
//! (C#'s `TimeSeriesQueryStreamResultBase<TResult>.StreamAsync`).

use crate::documents::operations::time_series::{
    TimeSeriesEntry, TimeSeriesEntryType, TimeSeriesValues, TypedTimeSeriesEntry,
};
use crate::exceptions::{Error, Result as ClientResult};
use chrono::{DateTime, NaiveDate, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::marker::PhantomData;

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

/// Port of `ITimeSeriesQueryStreamResult` (`TimeSeriesQueryStreamResultBase<TResult>`): the
/// result of a time-series query whose entries can be streamed one by one, with
/// [`DocumentQuery::stream_time_series`](crate::documents::session::DocumentQuery::stream_time_series).
///
/// Implemented by [`TimeSeriesRawResult`], [`TimeSeriesAggregationResult`] and their typed
/// forms. A type of your own can implement it to read the entries as another type.
pub trait TimeSeriesQueryStreamResult {
    /// Port of `TResult` (an `ITimeSeriesQueryStreamEntry`): what each entry of the result
    /// is read as.
    type Entry: DeserializeOwned + Send + 'static;
}

impl TimeSeriesQueryStreamResult for TimeSeriesRawResult {
    type Entry = TimeSeriesEntry;
}

impl TimeSeriesQueryStreamResult for TimeSeriesAggregationResult {
    type Entry = TimeSeriesRangeAggregation;
}

impl<V: TimeSeriesValues + Send + 'static> TimeSeriesQueryStreamResult
    for TypedTimeSeriesRawResult<V>
{
    type Entry = TypedTimeSeriesEntry<V>;
}

impl<V: TimeSeriesValues + Send + 'static> TimeSeriesQueryStreamResult
    for TypedTimeSeriesAggregationResult<V>
{
    type Entry = TypedTimeSeriesRangeAggregation<V>;
}

/// Port of `TimeSeriesRawResult<T>`: the entries a time-series query selected, with their
/// values read into a `V`.
///
/// ```no_run
/// # use ravendb_client::prelude::*;
/// # #[derive(Debug, Default, serde::Serialize, serde::Deserialize, Document)]
/// # struct User { id: Option<String> }
/// use ravendb_client::TimeSeriesValues;
/// use ravendb_client::documents::queries::time_series::TypedTimeSeriesRawResult;
///
/// #[derive(Debug, Default, TimeSeriesValues)]
/// struct HeartRate {
///     #[time_series_value(0)]
///     bpm: f64,
/// }
///
/// # async fn demo(session: &mut DocumentSession) -> ravendb_client::Result<()> {
/// let results = session
///     .query::<User>()
///     .select_time_series::<TypedTimeSeriesRawResult<HeartRate>>("from HeartRates")
///     .to_list()
///     .await?;
/// for entry in &results[0].results {
///     println!("{}: {}", entry.timestamp, entry.value.bpm);
/// }
/// # Ok(())
/// # }
/// ```
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", bound(deserialize = "V: TimeSeriesValues"))]
#[non_exhaustive]
pub struct TypedTimeSeriesRawResult<V> {
    /// Port of `TimeSeriesQueryResult.Count`: the number of entries.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub count: i64,
    /// Port of `Results`.
    #[serde(default = "Vec::new")]
    pub results: Vec<TypedTimeSeriesEntry<V>>,
}

impl<V> Default for TypedTimeSeriesRawResult<V> {
    fn default() -> Self {
        Self {
            count: 0,
            results: Vec::new(),
        }
    }
}

impl<V: TimeSeriesValues> TypedTimeSeriesRawResult<V> {
    /// The typed result of a plain one.
    pub fn from_untyped(result: TimeSeriesRawResult) -> ClientResult<Self> {
        Ok(Self {
            count: result.count,
            results: result
                .results
                .into_iter()
                .map(TypedTimeSeriesEntry::from_entry)
                .collect::<ClientResult<_>>()?,
        })
    }
}

/// Port of `TimeSeriesAggregationResult<T>`: the ranges of an aggregating time-series query,
/// with each aggregation read into a `V`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase", bound(deserialize = ""))]
#[non_exhaustive]
pub struct TypedTimeSeriesAggregationResult<V> {
    /// Port of `TimeSeriesQueryResult.Count`: the number of entries aggregated.
    #[serde(default, deserialize_with = "lenient_i64")]
    pub count: i64,
    /// Port of `Results`.
    #[serde(default = "Vec::new")]
    pub results: Vec<TypedTimeSeriesRangeAggregation<V>>,
}

impl<V> Default for TypedTimeSeriesAggregationResult<V> {
    fn default() -> Self {
        Self {
            count: 0,
            results: Vec::new(),
        }
    }
}

impl<V> TypedTimeSeriesAggregationResult<V> {
    /// The typed result of a plain one.
    pub fn from_untyped(result: TimeSeriesAggregationResult) -> Self {
        Self {
            count: result.count,
            results: result
                .results
                .into_iter()
                .map(TypedTimeSeriesRangeAggregation::from_untyped)
                .collect(),
        }
    }
}

/// Port of `TimeSeriesRangeAggregation<T>`: one range of an aggregation whose aggregations
/// are read into a `V`: [`max()`](Self::max), [`min()`](Self::min) and the others give the
/// selected aggregation of every value as a `V`.
///
/// The fields are those of [`TimeSeriesRangeAggregation`] (C#'s base class): the aggregations
/// as the server sent them, a number per value.
///
/// ```
/// use ravendb_client::TimeSeriesValues;
/// use ravendb_client::documents::queries::time_series::TypedTimeSeriesRangeAggregation;
///
/// #[derive(Debug, Default, PartialEq, TimeSeriesValues)]
/// struct StockPrice {
///     #[time_series_value(0)]
///     open: f64,
///     #[time_series_value(1)]
///     close: f64,
/// }
///
/// let range: TypedTimeSeriesRangeAggregation<StockPrice> = serde_json::from_str(
///     r#"{"From":"2024-01-01T00:00:00.0000000Z","To":"2024-01-02T00:00:00.0000000Z",
///         "Count":[4.0,4.0],"Max":[12.5,13.0]}"#,
/// )
/// .unwrap();
/// assert_eq!(range.max().unwrap(), StockPrice { open: 12.5, close: 13.0 });
/// assert_eq!(range.count().unwrap().close, 4.0);
/// // `min()` wasn't selected.
/// assert!(range.min().is_err());
/// ```
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct TypedTimeSeriesRangeAggregation<V> {
    /// Port of the base `Count`.
    pub count: Option<Vec<i64>>,
    /// Port of the base `Max`.
    pub max: Option<Vec<f64>>,
    /// Port of the base `Min`.
    pub min: Option<Vec<f64>>,
    /// Port of the base `Last`.
    pub last: Option<Vec<f64>>,
    /// Port of the base `First`.
    pub first: Option<Vec<f64>>,
    /// Port of the base `Average`.
    pub average: Option<Vec<f64>>,
    /// Port of the base `Sum`.
    pub sum: Option<Vec<f64>>,
    /// Port of `Percentile`.
    pub percentile: Option<Vec<f64>>,
    /// Port of `Slope`.
    pub slope: Option<Vec<f64>>,
    /// Port of `StandardDeviation`.
    pub standard_deviation: Option<Vec<f64>>,
    /// Port of `From`: .NET's `DateTime.MinValue` (year 1) when the range has no start.
    pub from: DateTime<Utc>,
    /// Port of `To`: .NET's `DateTime.MaxValue` (year 9999) when the range has no end.
    pub to: DateTime<Utc>,
    /// Port of `Key`: the group key, for queries grouped by tag or another value.
    pub key: Option<Value>,
    _values: PhantomData<fn() -> V>,
}

impl<V> TypedTimeSeriesRangeAggregation<V> {
    /// The typed range of a plain one.
    pub fn from_untyped(range: TimeSeriesRangeAggregation) -> Self {
        Self {
            count: range.count,
            max: range.max,
            min: range.min,
            last: range.last,
            first: range.first,
            average: range.average,
            sum: range.sum,
            percentile: range.percentile,
            slope: range.slope,
            standard_deviation: range.standard_deviation,
            from: range.from,
            to: range.to,
            key: range.key,
            _values: PhantomData,
        }
    }
}

impl<'de, V> Deserialize<'de> for TypedTimeSeriesRangeAggregation<V> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        TimeSeriesRangeAggregation::deserialize(deserializer).map(Self::from_untyped)
    }
}

/// C#'s `InvalidOperationException` of a typed aggregation the query didn't select.
fn not_selected(name: &str, function: &str) -> Error {
    Error::invalid_operation(format!(
        "'{name}' is not found in the results. Maybe you forget to 'select {function}()' in \
         the query?"
    ))
}

fn typed<V: TimeSeriesValues>(
    values: Option<&Vec<f64>>,
    name: &str,
    function: &str,
) -> ClientResult<V> {
    values
        .map(|values| V::from_values(values))
        .ok_or_else(|| not_selected(name, function))
}

impl<V: TimeSeriesValues> TypedTimeSeriesRangeAggregation<V> {
    /// Port of the typed `Max`: the maximum of each value. Fails unless the query selected
    /// `max()`.
    pub fn max(&self) -> ClientResult<V> {
        typed(self.max.as_ref(), "Max", "max")
    }

    /// Port of the typed `Min`: the minimum of each value. Fails unless the query selected
    /// `min()`.
    pub fn min(&self) -> ClientResult<V> {
        typed(self.min.as_ref(), "Min", "min")
    }

    /// Port of the typed `Last`: the last of each value. Fails unless the query selected
    /// `last()`.
    pub fn last(&self) -> ClientResult<V> {
        typed(self.last.as_ref(), "Last", "last")
    }

    /// Port of the typed `First`: the first of each value. Fails unless the query selected
    /// `first()`.
    pub fn first(&self) -> ClientResult<V> {
        typed(self.first.as_ref(), "First", "first")
    }

    /// Port of the typed `Average`: the average of each value. Fails unless the query
    /// selected `avg()`.
    pub fn average(&self) -> ClientResult<V> {
        typed(self.average.as_ref(), "Average", "avg")
    }

    /// Port of the typed `Sum`: the sum of each value. Fails unless the query selected
    /// `sum()`.
    pub fn sum(&self) -> ClientResult<V> {
        typed(self.sum.as_ref(), "Sum", "sum")
    }

    /// Port of the typed `Count`: the number of entries with each value. Fails unless the
    /// query selected `count()`.
    pub fn count(&self) -> ClientResult<V> {
        // Counts are far below 2^53, so they are exact as `f64`.
        #[allow(clippy::cast_precision_loss)]
        let counts: Option<Vec<f64>> = self
            .count
            .as_ref()
            .map(|counts| counts.iter().map(|count| *count as f64).collect());
        typed(counts.as_ref(), "Count", "count")
    }
}

crate::util::macros::server_enum! {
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

crate::util::macros::server_enum! {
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

    #[derive(Debug, Default, Clone, PartialEq)]
    struct StockPrice {
        open: f64,
        close: f64,
    }

    impl TimeSeriesValues for StockPrice {
        fn value_names() -> &'static [&'static str] {
            &["Open", "Close"]
        }

        fn to_values(&self) -> Vec<f64> {
            vec![self.open, self.close]
        }

        fn from_values(values: &[f64]) -> Self {
            Self {
                open: values.first().copied().unwrap_or(f64::NAN),
                close: values.get(1).copied().unwrap_or(f64::NAN),
            }
        }
    }

    fn price(open: f64, close: f64) -> StockPrice {
        StockPrice { open, close }
    }

    #[test]
    fn reads_typed_raw_results() {
        let json = json!({
            "Count": 2,
            "Results": [{
                "Tag": "watches/fitbit",
                "Timestamp": "2024-01-01T00:00:00.0000000Z",
                "Values": [10.0, 12.5],
                "IsRollup": false
            }, {
                "Tag": null,
                "Timestamp": "2024-01-02T00:00:00.0000000Z",
                "Values": [11.0],
                "IsRollup": false
            }]
        });
        let typed: TypedTimeSeriesRawResult<StockPrice> =
            serde_json::from_value(json.clone()).unwrap();
        assert_eq!(typed.count, 2);
        assert_eq!(typed.results.len(), 2);
        assert_eq!(typed.results[0].tag.as_deref(), Some("watches/fitbit"));
        assert_eq!(typed.results[0].value, price(10.0, 12.5));
        assert_eq!(typed.results[0].values, [10.0, 12.5]);
        // A value the entry doesn't have is NaN, as in C#.
        assert_eq!(typed.results[1].value.open, 11.0);
        assert!(typed.results[1].value.close.is_nan());

        let plain: TimeSeriesRawResult = serde_json::from_value(json).unwrap();
        let converted = TypedTimeSeriesRawResult::<StockPrice>::from_untyped(plain).unwrap();
        assert_eq!(converted.count, 2);
        assert_eq!(converted.results[0], typed.results[0]);

        let empty: TypedTimeSeriesRawResult<StockPrice> =
            serde_json::from_value(json!({})).unwrap();
        assert_eq!(empty.count, 0);
        assert!(empty.results.is_empty());
        assert_eq!(empty, TypedTimeSeriesRawResult::default());
    }

    #[test]
    fn reads_typed_aggregation_results() {
        let json = json!({
            "Count": 5,
            "Results": [{
                "From": "2024-01-01T00:00:00.0000000Z",
                "To": "2024-01-02T00:00:00.0000000Z",
                "Key": null,
                "Count": [3.0, 2.0],
                "Min": [9.0, 10.0],
                "Max": [12.0, 13.5],
                "Average": [10.5, 11.75],
                "First": [9.5, 10.0],
                "Last": [12.0, 13.0],
                "Sum": [31.5, 23.5]
            }, {
                "From": "2024-01-02T00:00:00.0000000Z",
                "To": "2024-01-03T00:00:00.0000000Z",
                "Key": "watch",
                "Max": [14.0]
            }]
        });
        let typed: TypedTimeSeriesAggregationResult<StockPrice> =
            serde_json::from_value(json.clone()).unwrap();
        assert_eq!(typed.count, 5);
        let range = &typed.results[0];
        assert_eq!(range.from.to_rfc3339(), "2024-01-01T00:00:00+00:00");
        assert_eq!(range.to.to_rfc3339(), "2024-01-02T00:00:00+00:00");
        assert_eq!(range.max().unwrap(), price(12.0, 13.5));
        assert_eq!(range.min().unwrap(), price(9.0, 10.0));
        assert_eq!(range.average().unwrap(), price(10.5, 11.75));
        assert_eq!(range.first().unwrap(), price(9.5, 10.0));
        assert_eq!(range.last().unwrap(), price(12.0, 13.0));
        assert_eq!(range.sum().unwrap(), price(31.5, 23.5));
        assert_eq!(range.count().unwrap(), price(3.0, 2.0));
        // The base class's fields.
        assert_eq!(range.max.as_deref(), Some(&[12.0, 13.5][..]));
        assert_eq!(range.count.as_deref(), Some(&[3, 2][..]));

        // What the query didn't select fails with C#'s message.
        let range = &typed.results[1];
        assert_eq!(range.key, Some(json!("watch")));
        assert_eq!(range.max().unwrap().open, 14.0);
        assert!(range.max().unwrap().close.is_nan());
        let error = range.min().unwrap_err();
        assert!(matches!(error, Error::InvalidOperation { .. }), "{error:?}");
        assert!(
            error.to_string().contains(
                "'Min' is not found in the results. Maybe you forget to 'select min()' in the query?"
            ),
            "{error}"
        );
        let error = range.average().unwrap_err().to_string();
        assert!(error.contains("'Average' is not found"), "{error}");
        assert!(error.contains("'select avg()'"), "{error}");
        for (missing, name) in [
            (range.last(), "Last"),
            (range.first(), "First"),
            (range.sum(), "Sum"),
            (range.count(), "Count"),
        ] {
            let error = missing.unwrap_err().to_string();
            assert!(error.contains(&format!("'{name}' is not found")), "{error}");
        }

        let plain: TimeSeriesAggregationResult = serde_json::from_value(json).unwrap();
        let converted = TypedTimeSeriesAggregationResult::<StockPrice>::from_untyped(plain);
        assert_eq!(converted, typed);
        assert_eq!(
            TypedTimeSeriesAggregationResult::<StockPrice>::default().results,
            vec![]
        );
    }

    #[test]
    fn stream_results_name_their_entries() {
        fn entry_of<R: TimeSeriesQueryStreamResult>() -> &'static str {
            std::any::type_name::<R::Entry>()
        }
        assert!(entry_of::<TimeSeriesRawResult>().ends_with("::TimeSeriesEntry"));
        assert!(
            entry_of::<TimeSeriesAggregationResult>().ends_with("::TimeSeriesRangeAggregation")
        );
        assert!(
            entry_of::<TypedTimeSeriesRawResult<StockPrice>>().contains("TypedTimeSeriesEntry<")
        );
        assert!(
            entry_of::<TypedTimeSeriesAggregationResult<StockPrice>>()
                .contains("TypedTimeSeriesRangeAggregation<")
        );
    }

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
