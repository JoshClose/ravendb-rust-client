//! Port of `Raven.Client.Documents.Indexes.TimeSeries`: indexes over time series.
//!
//! | C# | Rust |
//! |---|---|
//! | `TimeSeriesIndexDefinition` | [`IndexDefinition::for_time_series`](super::IndexDefinition::for_time_series) |
//! | `TimeSeriesIndexDefinitionBuilder` | [`IndexDefinitionBuilder::for_time_series`](super::IndexDefinitionBuilder::for_time_series) |
//! | `AbstractTimeSeriesIndexCreationTask`, `AbstractMultiMapTimeSeriesIndexCreationTask`, `AbstractJavaScriptTimeSeriesIndexCreationTask`, `AbstractGenericTimeSeriesIndexCreationTask` | [`IndexCreationTask`](super::IndexCreationTask) |
//! | the query source of `AddMap(timeSeries, map)` | [`query_source`] |
//!
//! Not ported: `TimeSeriesSegment` and its entries, the types of LINQ map parameters (maps
//! are strings).
//!
//! ```
//! use ravendb_client::documents::indexes::{IndexDefinitionBuilder, IndexSourceType, time_series};
//!
//! let source = time_series::query_source(Some("Companies"), Some("HeartRate"))?;
//! let definition = IndexDefinitionBuilder::for_time_series("Companies/ByHeartRate")
//!     .map(format!(
//!         "from ts in {source} from entry in ts.Entries select new {{ HeartBeat = entry.Values[0] }}"
//!     ))
//!     .build()?;
//! assert_eq!(definition.source_type()?, IndexSourceType::TimeSeries);
//! # Ok::<(), ravendb_client::Error>(())
//! ```

use super::IndexSourceType;
use super::counters::named_source;
use crate::exceptions::Result;

/// The source a time-series map starts from, as the C# time-series tasks build it:
/// `timeSeries` (every time series of every document), `timeSeries.Companies`,
/// `timeSeries.Companies.HeartRate` or `timeSeries.Companies[@"Heart Rate"]`.
///
/// Fails if `time_series` is blank, or set without a collection.
pub fn query_source(collection: Option<&str>, time_series: Option<&str>) -> Result<String> {
    named_source(
        collection,
        time_series,
        IndexSourceType::TimeSeries,
        "timeSeries",
        "TimeSeries",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exceptions::Error;

    #[test]
    fn builds_sources_like_csharp() {
        assert_eq!(query_source(None, None).unwrap(), "timeSeries");
        assert_eq!(
            query_source(Some("Users"), Some("Heart \"Rate\"")).unwrap(),
            r#"timeSeries.Users[@"Heart ""Rate"""]"#
        );
        assert_eq!(
            query_source(Some("Order Lines"), Some("Rate")).unwrap(),
            r#"timeSeries[@"Order Lines"].Rate"#
        );
        assert!(matches!(
            query_source(None, Some("Rate")),
            Err(Error::NotSupported { .. })
        ));
    }
}
