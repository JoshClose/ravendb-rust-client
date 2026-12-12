//! Port of the session's time series: `SessionDocumentTimeSeries.cs`,
//! `SessionTimeSeriesBase.cs`, `AsyncSessionDocumentTimeSeries.cs`,
//! `AsyncDocumentSession.TimeSeriesFor.cs` and the time-series parts of
//! `InMemoryDocumentSessionOperations.cs` (`TimeSeriesByDocId`, `RegisterTimeSeries`).

use crate::documents::operations::time_series::TimeSeriesRangeResult;
use crate::documents::session::AdvancedSessionOperations;
use crate::exceptions::Result;
use serde_json::Value;
use std::collections::HashMap;

/// C#'s `TimeSeriesByDocId`, keyed by lowercase document id (`id_key`).
pub(crate) type TimeSeriesByDocId = HashMap<String, TimeSeriesCache>;

/// The time-series ranges of one document the session knows.
#[derive(Debug, Clone, Default)]
#[allow(dead_code, reason = "filled in by the session time series")]
pub(crate) struct TimeSeriesCache {
    /// Ranges by lowercase time-series name, sorted by `from`.
    pub(crate) by_name: HashMap<String, Vec<TimeSeriesRangeResult>>,
}

impl AdvancedSessionOperations {
    /// Port of `RegisterTimeSeries`: the time-series includes of a load or query.
    pub(crate) fn register_time_series(
        &mut self,
        time_series_includes: Option<&Value>,
    ) -> Result<()> {
        let _ = time_series_includes;
        Ok(())
    }
}
