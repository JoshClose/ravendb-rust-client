//! Port of `Raven.Client.Documents.Operations.TimeSeries`: reading and writing the time
//! series of documents, and the database's time-series configuration (rollup and retention
//! policies, value names).
//!
//! | C# | Rust |
//! |---|---|
//! | `TimeSeriesOperation` (with `AppendOperation`, `DeleteOperation`, `IncrementOperation`) | [`TimeSeriesOperation`] |
//! | `TimeSeriesBatchOperation` | [`TimeSeriesBatchOperation`] |
//! | `GetTimeSeriesOperation` | [`GetTimeSeriesOperation`] |
//! | `GetMultipleTimeSeriesOperation` | [`GetMultipleTimeSeriesOperation`] |
//! | `GetMultipleTimeSeriesRangesCommand` (internal) | [`GetMultipleTimeSeriesRangesCommand`] |
//! | `GetTimeSeriesStatisticsOperation` | [`GetTimeSeriesStatisticsOperation`] |
//! | `ConfigureTimeSeriesOperation` | [`ConfigureTimeSeriesOperation`] |
//! | `ConfigureTimeSeriesPolicyOperation`, `ConfigureRawTimeSeriesPolicyOperation`, `RemoveTimeSeriesPolicyOperation` | [`ConfigureTimeSeriesPolicyOperation`], [`ConfigureRawTimeSeriesPolicyOperation`], [`RemoveTimeSeriesPolicyOperation`] |
//! | `ConfigureTimeSeriesValueNamesOperation` (and its `Parameters`) | [`ConfigureTimeSeriesValueNamesOperation`], [`ConfigureTimeSeriesValueNamesParameters`] |
//! | `TimeSeriesConfiguration`, `TimeSeriesCollectionConfiguration`, `TimeSeriesPolicy`, `RawTimeSeriesPolicy` | same names |
//! | `TimeSeriesRange`, `TimeSeriesTimeRange`, `TimeSeriesCountRange`, `AbstractTimeSeriesRange`, `TimeSeriesRangeType` | same names ([`AbstractTimeSeriesRange`] is an enum) |
//! | `TimeSeriesRangeResult`, `TimeSeriesDetails`, `TimeSeriesStatistics`, `TimeSeriesItemDetail` | same names |
//! | `Session.TimeSeries.TimeSeriesEntry` (the plain one) | [`TimeSeriesEntry`] |
//! | `Session.TimeSeries.TimeSeriesEntry<T>` | [`TypedTimeSeriesEntry`] |
//! | `Session.TimeSeries.TimeSeriesRollupEntry<TValues>` | [`TimeSeriesRollupEntry`] |
//! | `TimeSeriesValueAttribute`, `TimeSeriesValuesHelper` | [`TimeSeriesValues`] and `#[derive(TimeSeriesValues)]` (ADR-0010) |
//! | `TimeSeriesRangeResult<TValues>` | [`TypedTimeSeriesRangeResult`] |
//! | `GetTimeSeriesOperation<TValues>` | [`GetTimeSeriesOperation::typed`] ([`TypedGetTimeSeriesOperation`]) |
//!
//! The store-level helpers (`store.TimeSeries` in C#) are
//! [`TimeSeriesOperations`](crate::documents::time_series::TimeSeriesOperations), and the
//! durations of policies are [`TimeValue`](crate::util::TimeValue)s.

mod configure_time_series;
mod configure_time_series_policy;
mod configure_time_series_value_names;
mod entry;
#[cfg(test)]
mod fixture_tests;
mod get_multiple_time_series;
mod get_multiple_time_series_ranges;
mod get_time_series;
mod get_time_series_statistics;
mod time_series_batch;
mod time_series_collection_configuration;
mod time_series_configuration;
mod time_series_details;
mod time_series_operation;
mod time_series_range;
mod time_series_range_result;
mod time_series_statistics;
mod typed;

pub use configure_time_series::{
    ConfigureTimeSeriesCommand, ConfigureTimeSeriesOperation, ConfigureTimeSeriesOperationResult,
};
pub use configure_time_series_policy::{
    ConfigureRawTimeSeriesPolicyOperation, ConfigureTimeSeriesPolicyCommand,
    ConfigureTimeSeriesPolicyOperation, RemoveTimeSeriesPolicyCommand,
    RemoveTimeSeriesPolicyOperation,
};
pub use configure_time_series_value_names::{
    ConfigureTimeSeriesValueNamesCommand, ConfigureTimeSeriesValueNamesOperation,
    ConfigureTimeSeriesValueNamesParameters,
};
pub use entry::TimeSeriesEntry;
pub use get_multiple_time_series::{GetMultipleTimeSeriesCommand, GetMultipleTimeSeriesOperation};
pub use get_multiple_time_series_ranges::{
    GetMultipleTimeSeriesRangesCommand, GetMultipleTimeSeriesRangesResponse,
};
pub use get_time_series::{
    GetTimeSeriesCommand, GetTimeSeriesOperation, TypedGetTimeSeriesCommand,
    TypedGetTimeSeriesOperation,
};
pub use get_time_series_statistics::{
    GetTimeSeriesStatisticsCommand, GetTimeSeriesStatisticsOperation,
};
pub use time_series_batch::{TimeSeriesBatchCommand, TimeSeriesBatchOperation};
pub use time_series_collection_configuration::{
    RawTimeSeriesPolicy, TimeSeriesCollectionConfiguration, TimeSeriesPolicy,
};
pub use time_series_configuration::{DEFAULT_POLICY_CHECK_FREQUENCY, TimeSeriesConfiguration};
pub use time_series_details::TimeSeriesDetails;
pub use time_series_operation::{
    AppendOperation, DeleteOperation, IncrementOperation, TimeSeriesOperation,
};
pub use time_series_range::{
    AbstractTimeSeriesRange, TimeSeriesCountRange, TimeSeriesRange, TimeSeriesRangeType,
    TimeSeriesTimeRange,
};
pub use time_series_range_result::TimeSeriesRangeResult;
pub(crate) use time_series_range_result::{date_time_max_value, date_time_min_value};
pub use time_series_statistics::{TimeSeriesItemDetail, TimeSeriesStatistics};
pub use typed::{
    TimeSeriesEntryType, TimeSeriesRollupEntry, TimeSeriesValues, TypedTimeSeriesEntry,
    TypedTimeSeriesRangeResult,
};
