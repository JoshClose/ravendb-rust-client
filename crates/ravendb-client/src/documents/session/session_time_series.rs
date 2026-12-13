//! Port of the session's time series: `SessionDocumentTimeSeries.cs` and
//! `AsyncSessionDocumentTimeSeries.cs` (merged), `SessionTimeSeriesBase.cs`,
//! `ISessionDocumentTimeSeries*.cs`, `IAsyncSessionDocumentTimeSeries.cs`,
//! `DocumentSession.TimeSeriesFor.cs` and `AsyncDocumentSession.TimeSeriesFor.cs` (merged),
//! and the time-series parts of `InMemoryDocumentSessionOperations.cs` (`TimeSeriesByDocId`,
//! `RegisterTimeSeries`, `AddToCache`, `ValidateTimeSeriesName`).
//!
//! | C# | Rust |
//! |---|---|
//! | `session.TimeSeriesFor(id or entity, name)` | [`DocumentSession::time_series_for`], [`DocumentSession::time_series_for_entity`] → [`SessionDocumentTimeSeries`] |
//! | `session.TimeSeriesFor<TValues>(id or entity, name)` | [`DocumentSession::typed_time_series_for`] (and `_entity`) → [`SessionDocumentTypedTimeSeries`] |
//! | `session.TimeSeriesRollupFor<TValues>(id or entity, policy, raw)` | [`DocumentSession::time_series_rollup_for`] (and `_entity`) → [`SessionDocumentRollupTypedTimeSeries`] |
//! | `session.IncrementalTimeSeriesFor(id or entity, name)` | [`DocumentSession::incremental_time_series_for`] (and `_entity`) → [`SessionDocumentIncrementalTimeSeries`] |
//! | `session.IncrementalTimeSeriesFor<TValues>(id or entity, name)` | [`DocumentSession::typed_incremental_time_series_for`] (and `_entity`) → [`SessionDocumentTypedIncrementalTimeSeries`] |
//! | `GetAsync(from, to, includes, start, pageSize)` | `get()`, a [`TimeSeriesGetBuilder`] |
//! | `StreamAsync(from, to, offset)` | `stream()`, a [`TimeSeriesStreamBuilder`] |
//!
//! The session caches the ranges it reads (and the ranges loads include) by document and
//! time series, and serves later reads of those ranges without a request; reads of a partly
//! cached range ask the server for the gaps only.
//!
//! `StreamAsync(from, to, offset)` is `stream()` on every handle, a
//! [`TimeSeriesStreamBuilder`]: the entries are read from the response one by one, without
//! the cache.

mod cache;
mod document_time_series;
mod stream;
mod typed;

pub use document_time_series::{
    SessionDocumentIncrementalTimeSeries, SessionDocumentTimeSeries, TimeSeriesGetBuilder,
};
pub use stream::TimeSeriesStreamBuilder;
pub use typed::{
    SessionDocumentRollupTypedTimeSeries, SessionDocumentTypedIncrementalTimeSeries,
    SessionDocumentTypedTimeSeries,
};

use crate::documents::operations::time_series::TimeSeriesRangeResult;
use crate::documents::session::AdvancedSessionOperations;
use crate::exceptions::{Error, Result};
use serde::Deserialize as _;
use serde_json::Value;
use std::collections::HashMap;

/// C#'s `TimeSeriesByDocId`, keyed by lowercase document id (`id_key`).
pub(crate) type TimeSeriesByDocId = HashMap<String, TimeSeriesCache>;

/// The time-series ranges of one document the session knows (C#'s case-insensitive
/// `Dictionary<string, List<TimeSeriesRangeResult>>`).
#[derive(Debug, Clone, Default)]
pub(crate) struct TimeSeriesCache {
    /// Ranges by lowercase time-series name, sorted by `from`, not overlapping.
    by_name: HashMap<String, Vec<TimeSeriesRangeResult>>,
}

impl TimeSeriesCache {
    /// The cached ranges of a time series.
    pub(crate) fn ranges(&self, name: &str) -> Option<&Vec<TimeSeriesRangeResult>> {
        self.by_name.get(&name.to_lowercase())
    }

    /// The cached ranges of a time series, added if missing.
    pub(crate) fn ranges_mut(&mut self, name: &str) -> &mut Vec<TimeSeriesRangeResult> {
        self.by_name.entry(name.to_lowercase()).or_default()
    }

    /// The cached ranges of a time series, if any.
    pub(crate) fn existing_ranges_mut(
        &mut self,
        name: &str,
    ) -> Option<&mut Vec<TimeSeriesRangeResult>> {
        self.by_name.get_mut(&name.to_lowercase())
    }

    /// Forgets a time series.
    pub(crate) fn remove(&mut self, name: &str) {
        self.by_name.remove(&name.to_lowercase());
    }
}

impl AdvancedSessionOperations {
    /// Port of `RegisterTimeSeries`: adds the time-series includes of a load or query
    /// (`{ docId: { name: [range, …] } }`) to the cache, merging them with the ranges already
    /// there.
    pub(crate) fn register_time_series(
        &mut self,
        time_series_includes: Option<&Value>,
    ) -> Result<()> {
        if self.no_tracking {
            return Ok(());
        }
        let Some(Value::Object(by_id)) = time_series_includes else {
            return Ok(());
        };
        for (id, by_name) in by_id {
            if by_name.is_null() {
                continue;
            }
            let Value::Object(by_name) = by_name else {
                return Err(Error::InvalidData {
                    message: format!(
                        "Unable to read time series range results on document : '{id}'."
                    ),
                    source: None,
                });
            };
            let cache = self
                .time_series_by_doc_id
                .entry(super::in_memory_document_session_operations::id_key(id))
                .or_default();
            for (name, ranges) in by_name {
                if ranges.is_null() {
                    continue;
                }
                let invalid = || Error::InvalidData {
                    message: format!(
                        "Unable to read time series range results on document : '{id}', time \
                         series : '{name}' ."
                    ),
                    source: None,
                };
                let Value::Array(ranges) = ranges else {
                    return Err(invalid());
                };
                for range in ranges {
                    let range = TimeSeriesRangeResult::deserialize(range).map_err(|e| {
                        Error::InvalidData {
                            message: invalid().to_string(),
                            source: Some(Box::new(e)),
                        }
                    })?;
                    cache::add_range(cache.ranges_mut(name), range);
                }
            }
        }
        Ok(())
    }
}

/// Port of `ValidateTimeSeriesName`.
pub(crate) fn validate_time_series_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(invalid_data(
            "Time Series name must contain at least one character",
        ));
    }
    if starts_with_incremental_prefix(name) && !name.contains('@') {
        return Err(invalid_data(format!(
            "Time Series name cannot start with {} prefix",
            crate::constants::headers::INCREMENTAL_TIME_SERIES_PREFIX
        )));
    }
    Ok(())
}

/// Port of `ValidateIncrementalTimeSeriesName`.
pub(crate) fn validate_incremental_time_series_name(name: &str) -> Result<()> {
    if name.is_empty() {
        return Err(invalid_data(
            "Incremental Time Series name must contain at least one character",
        ));
    }
    if !starts_with_incremental_prefix(name) {
        return Err(invalid_data(format!(
            "Incremental Time Series name must start with {} prefix",
            crate::constants::headers::INCREMENTAL_TIME_SERIES_PREFIX
        )));
    }
    if name.contains('@') {
        return Err(invalid_data(
            "Time Series from type Rollup cannot be Incremental",
        ));
    }
    Ok(())
}

fn starts_with_incremental_prefix(name: &str) -> bool {
    let prefix = crate::constants::headers::INCREMENTAL_TIME_SERIES_PREFIX;
    name.get(..prefix.len())
        .is_some_and(|start| start.eq_ignore_ascii_case(prefix))
}

fn invalid_data(message: impl Into<String>) -> Error {
    Error::InvalidData {
        message: message.into(),
        source: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_are_validated_like_csharp() {
        assert!(validate_time_series_name("HeartRate").is_ok());
        assert!(validate_time_series_name("INC:Downloads@ByHour").is_ok());
        let error = validate_time_series_name("").unwrap_err().to_string();
        assert!(
            error.contains("must contain at least one character"),
            "{error}"
        );
        let error = validate_time_series_name("inc:Downloads")
            .unwrap_err()
            .to_string();
        assert!(error.contains("cannot start with INC: prefix"), "{error}");

        assert!(validate_incremental_time_series_name("INC:Downloads").is_ok());
        let error = validate_incremental_time_series_name("Downloads")
            .unwrap_err()
            .to_string();
        assert!(error.contains("must start with INC: prefix"), "{error}");
        let error = validate_incremental_time_series_name("INC:Downloads@ByHour")
            .unwrap_err()
            .to_string();
        assert!(error.contains("cannot be Incremental"), "{error}");
    }

    #[test]
    fn the_cache_ignores_the_case_of_names() {
        let mut cache = TimeSeriesCache::default();
        cache.ranges_mut("HeartRate").push(cache::range(
            Default::default(),
            Default::default(),
            Vec::new(),
        ));
        assert_eq!(cache.ranges("heartrate").map(Vec::len), Some(1));
        cache.remove("HEARTRATE");
        assert!(cache.ranges("HeartRate").is_none());
    }
}
