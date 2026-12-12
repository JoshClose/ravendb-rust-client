//! Port of `AbstractDocumentQuery.Includes.cs`: the includes a query takes from C#'s
//! `IncludeBuilder` beyond documents.

use super::AbstractDocumentQuery;
use crate::documents::operations::time_series::AbstractTimeSeriesRange;
use crate::documents::session::tokens::{
    CompareExchangeValueIncludesToken, CounterIncludesToken, RevisionIncludesToken,
    TimeSeriesIncludesToken,
};
use crate::exceptions::Result;
use chrono::{DateTime, Utc};

/// What C#'s `IncludeBuilder` collects for a query (`DocumentsToInclude`,
/// `CountersToIncludeBySourcePath`, `TimeSeriesToIncludeBySourceAlias`,
/// `RevisionsToIncludeByDateTime`, `RevisionsToIncludeByChangeVector`,
/// `CompareExchangeValuesToInclude`): the extension point for the session's include builder,
/// which hands it to [`AbstractDocumentQuery::include_builder`].
#[derive(Debug, Default)]
pub(crate) struct QueryIncludes {
    /// Document include paths.
    pub(crate) documents: Vec<String>,
    /// Counters by source path (`""` for the document itself): all counters, or these names.
    pub(crate) counters: Vec<(String, bool, Vec<String>)>,
    /// Time-series ranges by source path.
    pub(crate) time_series: Vec<(String, Vec<AbstractTimeSeriesRange>)>,
    /// Revisions created before this time.
    pub(crate) revisions_before: Option<DateTime<Utc>>,
    /// Paths of the change vectors of revisions to include.
    pub(crate) revisions_by_change_vector: Vec<String>,
    /// Paths of compare exchange keys to include.
    pub(crate) compare_exchange_values: Vec<String>,
}

impl AbstractDocumentQuery<'_> {
    /// Port of `Include(IncludeBuilder)`.
    #[allow(dead_code)] // called by the session's include builder once it covers queries
    pub(crate) fn include_builder(&mut self, includes: QueryIncludes) -> Result<()> {
        if !includes.documents.is_empty() {
            self.session.assert_no_includes_in_non_tracking_session()?;
            for document in includes.documents {
                self.document_includes.insert(document);
            }
        }
        self.include_counters(includes.counters)?;
        self.include_time_series(includes.time_series)?;
        if let Some(before) = includes.revisions_before {
            self.session.assert_no_includes_in_non_tracking_session()?;
            self.revisions_includes_tokens
                .get_or_insert_with(Vec::new)
                .push(RevisionIncludesToken::create_before(&before));
        }
        if !includes.revisions_by_change_vector.is_empty() {
            self.session.assert_no_includes_in_non_tracking_session()?;
            let tokens = self.revisions_includes_tokens.get_or_insert_with(Vec::new);
            for path in includes.revisions_by_change_vector {
                tokens.push(RevisionIncludesToken::create_path(path));
            }
        }
        if !includes.compare_exchange_values.is_empty() {
            self.session.assert_no_includes_in_non_tracking_session()?;
            self.compare_exchange_value_includes_tokens = Some(
                includes
                    .compare_exchange_values
                    .into_iter()
                    .map(CompareExchangeValueIncludesToken::create)
                    .collect(),
            );
        }
        Ok(())
    }

    /// Port of `IncludeCounters`.
    fn include_counters(&mut self, counters: Vec<(String, bool, Vec<String>)>) -> Result<()> {
        if counters.is_empty() {
            return Ok(());
        }
        self.session.assert_no_includes_in_non_tracking_session()?;
        let mut tokens = Vec::new();
        for (source_path, all, names) in counters {
            if all {
                tokens.push(CounterIncludesToken::all(source_path));
                continue;
            }
            for name in names {
                tokens.push(CounterIncludesToken::create(source_path.clone(), name));
            }
        }
        self.counter_includes_tokens = Some(tokens);
        Ok(())
    }

    /// Port of `IncludeTimeSeries`.
    fn include_time_series(
        &mut self,
        time_series: Vec<(String, Vec<AbstractTimeSeriesRange>)>,
    ) -> Result<()> {
        if time_series.is_empty() {
            return Ok(());
        }
        self.session.assert_no_includes_in_non_tracking_session()?;
        let mut tokens = Vec::new();
        for (source_path, ranges) in time_series {
            for range in ranges {
                tokens.push(TimeSeriesIncludesToken::create(source_path.clone(), range));
            }
        }
        self.time_series_includes_tokens = Some(tokens);
        Ok(())
    }
}
