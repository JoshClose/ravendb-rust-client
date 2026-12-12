//! Port of `Raven.Client/Documents/Session/Loaders/IncludeBuilder.cs`: what a load, a query
//! or a subscription brings along with its documents.
//!
//! C# builds the includes through a callback (`includes => includes.IncludeCounter("likes")`)
//! and throws from the builder methods. Here [`IncludeBuilder`] is a value built by chaining;
//! an invalid combination is kept and reported when the load or query runs, so the chain
//! stays infallible. Expression overloads (`x => x.CompanyId`) take the property path as a
//! string.
//!
//! One builder serves loads ([`LoadBuilder::with_includes`](super::LoadBuilder::with_includes)) and queries
//! ([`DocumentQuery::with_includes`](super::DocumentQuery::with_includes), C#'s
//! `Include(Action<IQueryIncludeBuilder>)`). The `_at` methods
//! ([`include_counter_at`](IncludeBuilder::include_counter_at),
//! [`include_time_series_at`](IncludeBuilder::include_time_series_at), …) are
//! `IQueryIncludeBuilder`'s path overloads: they include the counters or time series of the
//! documents a path of each result points to, so only queries use them.

use crate::constants;
use crate::documents::operations::time_series::{
    AbstractTimeSeriesRange, TimeSeriesCountRange, TimeSeriesRange, TimeSeriesRangeType,
    TimeSeriesTimeRange,
};
use crate::exceptions::{Error, Result};
use crate::util::TimeValue;
use chrono::{DateTime, Utc};
use indexmap::IndexSet;

/// Port of `IncludeBuilder<T>`: the documents, counters, time series, compare-exchange
/// values and revisions to load with documents, in the same request.
///
/// ```no_run
/// # use ravendb_client::Document;
/// # use serde::{Deserialize, Serialize};
/// # #[derive(Serialize, Deserialize, Document)]
/// # struct User { #[serde(default)] id: Option<String>, company_id: String }
/// use ravendb_client::documents::session::IncludeBuilder;
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let mut session = store.open_session()?;
/// let user = session
///     .load::<User>("users/1")
///     .with_includes(
///         IncludeBuilder::new()
///             .include_documents("CompanyId")
///             .include_counter("likes")
///             .include_time_series("Heart Rate"),
///     )
///     .await?;
/// // One request: the company, the counter and the time series came with the user.
/// assert_eq!(session.advanced().number_of_requests(), 1);
/// # Ok(()) }
/// ```
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct IncludeBuilder {
    documents: IndexSet<String>,
    alias: Option<String>,
    /// By source path, compared case-insensitively ("" is the loaded document).
    counters: Vec<(String, CounterIncludes)>,
    /// By source alias ("" is the loaded document); ranges compared by name,
    /// case-insensitively.
    time_series: Vec<(String, Vec<AbstractTimeSeriesRange>)>,
    compare_exchange_values: IndexSet<String>,
    revisions_by_change_vector: IndexSet<String>,
    revisions_before: Option<DateTime<Utc>>,
    time_series_tags: bool,
    time_series_document: bool,
    /// The first invalid include (C# throws from the builder method).
    error: Option<InvalidInclude>,
}

/// An invalid include, reported when the load runs.
#[derive(Debug, Clone)]
enum InvalidInclude {
    Argument(&'static str),
    Operation(&'static str),
}

impl From<InvalidInclude> for Error {
    fn from(invalid: InvalidInclude) -> Self {
        match invalid {
            InvalidInclude::Argument(message) => Error::invalid_argument(message),
            InvalidInclude::Operation(message) => Error::invalid_operation(message),
        }
    }
}

/// The counters to include for one source path (C#'s `(bool AllCounters, HashSet<string>
/// CountersToInclude)`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct CounterIncludes {
    pub(crate) all: bool,
    /// Names, deduplicated case-insensitively, in the order added.
    pub(crate) names: Vec<String>,
}

impl IncludeBuilder {
    /// An empty builder.
    pub fn new() -> Self {
        Self::default()
    }

    fn fail(&mut self, error: InvalidInclude) {
        if self.error.is_none() {
            self.error = Some(error);
        }
    }

    // --- documents ----------------------------------------------------------------------

    /// Port of `IncludeDocuments(path)`: the documents whose ids the loaded document holds
    /// at `path` (`CompanyId`, `Lines[].ProductId`, `Supplier(suppliers/)`).
    pub fn include_documents(mut self, path: impl Into<String>) -> Self {
        self.documents.insert(path.into());
        self
    }

    // --- counters -----------------------------------------------------------------------

    /// Port of `IncludeCounter(name)`.
    pub fn include_counter(self, name: impl Into<String>) -> Self {
        self.include_counter_at("", name)
    }

    /// Port of `IncludeCounters(names)`.
    pub fn include_counters<I, S>(self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.include_counters_at("", names)
    }

    /// Port of `IncludeAllCounters()`. Can't be combined with named counters.
    pub fn include_all_counters(self) -> Self {
        self.include_all_counters_at("")
    }

    fn counters_entry(&mut self, path: &str) -> Option<&mut CounterIncludes> {
        self.counters
            .iter_mut()
            .find(|(source, _)| source.eq_ignore_ascii_case(path))
            .map(|(_, includes)| includes)
    }

    /// Port of `AssertNotAllAndAddNewEntryIfNeeded`.
    fn named_counters_entry(&mut self, path: &str) -> Option<&mut CounterIncludes> {
        if self.counters_entry(path).is_some_and(|entry| entry.all) {
            self.fail(InvalidInclude::Operation(
                "IIncludeBuilder : You cannot use Counter(name) after using AllCounters() ",
            ));
            return None;
        }
        if self.counters_entry(path).is_none() {
            self.counters
                .push((path.to_owned(), CounterIncludes::default()));
        }
        self.counters_entry(path)
    }

    /// Port of `IQueryIncludeBuilder.IncludeCounter(path, name)`: a counter of the documents
    /// whose ids each query result holds at `source_path` (`""`: of the results
    /// themselves). Queries only; a load ignores counters at a path.
    pub fn include_counter_at(mut self, source_path: &str, name: impl Into<String>) -> Self {
        let name = name.into();
        if name.trim().is_empty() {
            self.fail(InvalidInclude::Argument(
                "name cannot be null or whitespace",
            ));
            return self;
        }
        if let Some(entry) = self.named_counters_entry(source_path) {
            add_case_insensitive(&mut entry.names, name);
        }
        self
    }

    /// Port of `IQueryIncludeBuilder.IncludeCounters(path, names)`: see
    /// [`include_counter_at`](Self::include_counter_at).
    pub fn include_counters_at<I, S>(mut self, source_path: &str, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let names: Vec<String> = names.into_iter().map(Into::into).collect();
        if self.named_counters_entry(source_path).is_none() {
            return self;
        }
        for name in names {
            if name.trim().is_empty() {
                self.fail(InvalidInclude::Operation(
                    "Counters(string[] names) : 'names' should not contain null or whitespace elements",
                ));
                return self;
            }
            if let Some(entry) = self.counters_entry(source_path) {
                add_case_insensitive(&mut entry.names, name);
            }
        }
        self
    }

    /// Port of `IQueryIncludeBuilder.IncludeAllCounters(path)`: every counter of the
    /// documents whose ids each query result holds at `source_path`. Queries only.
    pub fn include_all_counters_at(mut self, source_path: &str) -> Self {
        match self.counters_entry(source_path) {
            Some(entry) if !entry.all => {
                self.fail(InvalidInclude::Operation(
                    "IIncludeBuilder : You cannot use AllCounters() after using Counter(string name) or Counters(string[] names)",
                ));
            }
            Some(_) => {}
            None => self.counters.push((
                source_path.to_owned(),
                CounterIncludes {
                    all: true,
                    names: Vec::new(),
                },
            )),
        }
        self
    }

    // --- time series --------------------------------------------------------------------

    /// Port of `IncludeTimeSeries(name)`: every entry of the time series.
    pub fn include_time_series(self, name: impl Into<String>) -> Self {
        self.include_time_series_range(name, None, None)
    }

    /// Port of `IncludeTimeSeries(name, from, to)`: the entries between `from` and `to`
    /// (`None`: from the start, or to the end).
    pub fn include_time_series_range(
        self,
        name: impl Into<String>,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Self {
        self.include_time_series_at("", name, from, to)
    }

    /// Port of `IncludeTimeSeries(name, type, time)`: the entries within `time` of the end
    /// `range_type` names (only [`TimeSeriesRangeType::Last`]).
    pub fn include_time_series_by_time(
        self,
        name: impl Into<String>,
        range_type: TimeSeriesRangeType,
        time: TimeValue,
    ) -> Self {
        self.include_time_series_by_time_at("", name.into(), range_type, time)
    }

    /// Port of `IncludeTimeSeries(name, type, count)`: `count` entries at the end
    /// `range_type` names (only [`TimeSeriesRangeType::Last`]).
    pub fn include_time_series_by_count(
        self,
        name: impl Into<String>,
        range_type: TimeSeriesRangeType,
        count: i32,
    ) -> Self {
        self.include_time_series_by_count_at("", name.into(), range_type, count)
    }

    /// Port of `IncludeTimeSeries(names, type, time)`.
    pub fn include_time_series_names_by_time<I, S>(
        mut self,
        names: I,
        range_type: TimeSeriesRangeType,
        time: TimeValue,
    ) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for name in names {
            self = self.include_time_series_by_time_at("", name.into(), range_type, time.clone());
        }
        self
    }

    /// Port of `IncludeTimeSeries(names, type, count)`.
    pub fn include_time_series_names_by_count<I, S>(
        mut self,
        names: I,
        range_type: TimeSeriesRangeType,
        count: i32,
    ) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        for name in names {
            self = self.include_time_series_by_count_at("", name.into(), range_type, count);
        }
        self
    }

    /// Port of `IncludeAllTimeSeries(from, to)`: every time series of the document. Can't be
    /// combined with other time-series includes.
    pub fn include_all_time_series(
        self,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Self {
        self.include_time_series_at("", constants::time_series::ALL, from, to)
    }

    /// Port of `IncludeAllTimeSeries(type, time)`.
    pub fn include_all_time_series_by_time(
        self,
        range_type: TimeSeriesRangeType,
        time: TimeValue,
    ) -> Self {
        self.include_time_series_by_time_at(
            "",
            constants::time_series::ALL.to_owned(),
            range_type,
            time,
        )
    }

    /// Port of `IncludeAllTimeSeries(type, count)`.
    pub fn include_all_time_series_by_count(
        self,
        range_type: TimeSeriesRangeType,
        count: i32,
    ) -> Self {
        self.include_time_series_by_count_at(
            "",
            constants::time_series::ALL.to_owned(),
            range_type,
            count,
        )
    }

    /// Port of `ITimeSeriesIncludeBuilder.IncludeTags()` (subscriptions): the documents
    /// the entries' tags name.
    pub fn include_time_series_tags(mut self) -> Self {
        self.time_series_tags = true;
        self
    }

    /// Port of `ITimeSeriesIncludeBuilder.IncludeDocument()` (subscriptions): the document
    /// the time series belongs to.
    pub fn include_time_series_document(mut self) -> Self {
        self.time_series_document = true;
        self
    }

    /// Port of `AssertValid(alias, name)`.
    fn assert_valid_time_series(&mut self, alias: &str, name: &str) -> bool {
        if name.trim().is_empty() {
            self.fail(InvalidInclude::Argument(
                "name cannot be null or whitespace",
            ));
            return false;
        }
        if let Some((_, ranges)) = self.time_series.iter().find(|(a, _)| a == alias)
            && !ranges.is_empty()
        {
            if name == constants::time_series::ALL {
                self.fail(InvalidInclude::Operation(
                    "IIncludeBuilder : Cannot use 'IncludeAllTimeSeries' after using 'IncludeTimeSeries' or 'IncludeAllTimeSeries'.",
                ));
                return false;
            }
            if ranges
                .iter()
                .any(|range| range.name() == constants::time_series::ALL)
            {
                self.fail(InvalidInclude::Operation(
                    "IIncludeBuilder : Cannot use 'IncludeTimeSeries' or 'IncludeAllTimeSeries' after using 'IncludeAllTimeSeries'.",
                ));
                return false;
            }
        }
        true
    }

    fn add_time_series(&mut self, alias: &str, range: AbstractTimeSeriesRange) {
        let ranges = match self.time_series.iter().position(|(a, _)| a == alias) {
            Some(index) => &mut self.time_series[index].1,
            None => {
                self.time_series.push((alias.to_owned(), Vec::new()));
                &mut self.time_series.last_mut().expect("just pushed").1
            }
        };
        // C#'s HashSet with a name comparer: the first range for a name wins.
        if !ranges
            .iter()
            .any(|existing| existing.name().eq_ignore_ascii_case(range.name()))
        {
            ranges.push(range);
        }
    }

    /// Port of `IQueryIncludeBuilder.IncludeTimeSeries(path, name, from, to)`: a time series
    /// of the documents whose ids each query result holds at `path` (`""`: of the results
    /// themselves), between `from` and `to`. Queries only; a load ignores time series at a
    /// path.
    pub fn include_time_series_at(
        mut self,
        alias: &str,
        name: impl Into<String>,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Self {
        let name = name.into();
        if !self.assert_valid_time_series(alias, &name) {
            return self;
        }
        let mut range = TimeSeriesRange::new(name);
        range.from = from;
        range.to = to;
        self.add_time_series(alias, range.into());
        self
    }

    /// Port of `IncludeTimeSeriesByRangeTypeAndTime`.
    fn include_time_series_by_time_at(
        mut self,
        alias: &str,
        name: String,
        range_type: TimeSeriesRangeType,
        time: TimeValue,
    ) -> Self {
        if !self.assert_valid_time_series(alias, &name) {
            return self;
        }
        match range_type {
            TimeSeriesRangeType::None => {
                self.fail(InvalidInclude::Operation(
                    "Time range type cannot be set to 'None' when time is specified.",
                ));
                return self;
            }
            TimeSeriesRangeType::Last => {
                if time == TimeValue::default() {
                    self.fail(InvalidInclude::Operation(
                        "Time range type cannot be set to 'Last' when time is not specified.",
                    ));
                    return self;
                }
                if time.value() <= 0 {
                    self.fail(InvalidInclude::Operation(
                        "Time range type cannot be set to 'Last' when time is negative or zero.",
                    ));
                    return self;
                }
            }
        }
        self.add_time_series(
            alias,
            AbstractTimeSeriesRange::Time(TimeSeriesTimeRange::new(name, time, range_type)),
        );
        self
    }

    /// Port of `IncludeTimeSeriesByRangeTypeAndCount`.
    fn include_time_series_by_count_at(
        mut self,
        alias: &str,
        name: String,
        range_type: TimeSeriesRangeType,
        count: i32,
    ) -> Self {
        if !self.assert_valid_time_series(alias, &name) {
            return self;
        }
        match range_type {
            TimeSeriesRangeType::None => {
                self.fail(InvalidInclude::Operation(
                    "Time range type cannot be set to 'None' when count is specified.",
                ));
                return self;
            }
            TimeSeriesRangeType::Last => {
                if count <= 0 {
                    self.fail(InvalidInclude::Argument("count have to be positive."));
                    return self;
                }
            }
        }
        self.add_time_series(
            alias,
            AbstractTimeSeriesRange::Count(TimeSeriesCountRange::new(name, count, range_type)),
        );
        self
    }

    // --- compare exchange and revisions -------------------------------------------------

    /// Port of `IncludeCompareExchangeValue(path)`: the compare-exchange values whose keys
    /// the loaded document holds at `path`.
    pub fn include_compare_exchange_value(mut self, path: impl Into<String>) -> Self {
        self.compare_exchange_values.insert(path.into());
        self
    }

    /// Port of `IncludeRevisions(path)`: the revisions whose change vectors the loaded
    /// document holds at `path` (a string or an array of strings).
    pub fn include_revisions(mut self, path: impl Into<String>) -> Self {
        let path = path.into();
        if path.trim().is_empty() {
            self.fail(InvalidInclude::Argument(
                "path cannot be null or whitespace",
            ));
            return self;
        }
        self.revisions_by_change_vector.insert(path);
        self
    }

    /// Port of `IncludeRevisions(DateTime before)`: the revision of each loaded document
    /// as it was at `before`.
    pub fn include_revisions_before(mut self, before: DateTime<Utc>) -> Self {
        self.revisions_before = Some(before);
        self
    }

    // --- for loads and queries ----------------------------------------------------------

    /// Port of `WithAlias`: the query alias the `_at` includes refer to (the first one set
    /// stays).
    #[allow(
        dead_code,
        reason = "C# reads the alias only in LINQ (`AddAliasToIncludesTokens`), which isn't ported"
    )]
    pub(crate) fn set_alias(mut self, alias: impl Into<String>) -> Self {
        if self.alias.is_none() {
            self.alias = Some(alias.into());
        }
        self
    }

    /// Adds the includes of `other`, checked as if they had been added to this builder.
    pub(crate) fn merge(mut self, other: IncludeBuilder) -> Self {
        if let Some(error) = other.error {
            self.fail(error);
        }
        self.documents.extend(other.documents);
        for (path, includes) in other.counters {
            self = if includes.all {
                self.include_all_counters_at(&path)
            } else {
                self.include_counters_at(&path, includes.names)
            };
        }
        for (alias, ranges) in other.time_series {
            for range in ranges {
                if self.assert_valid_time_series(&alias, range.name()) {
                    self.add_time_series(&alias, range);
                }
            }
        }
        self.compare_exchange_values
            .extend(other.compare_exchange_values);
        self.revisions_by_change_vector
            .extend(other.revisions_by_change_vector);
        if other.revisions_before.is_some() {
            self.revisions_before = other.revisions_before;
        }
        self.time_series_tags |= other.time_series_tags;
        self.time_series_document |= other.time_series_document;
        if self.alias.is_none() {
            self.alias = other.alias;
        }
        self
    }

    /// The first invalid include, as C# would have thrown it.
    pub(crate) fn validate(&mut self) -> Result<()> {
        match self.error.take() {
            Some(error) => Err(error.into()),
            None => Ok(()),
        }
    }

    /// Port of `DocumentsToInclude`.
    pub(crate) fn documents(&self) -> impl ExactSizeIterator<Item = &String> {
        self.documents.iter()
    }

    /// Port of `Alias`.
    #[allow(
        dead_code,
        reason = "C# reads the alias only in LINQ (`AddAliasToIncludesTokens`), which isn't ported"
    )]
    pub(crate) fn alias(&self) -> Option<&str> {
        self.alias.as_deref()
    }

    /// Port of `CountersToInclude`: the named counters of the loaded documents.
    pub(crate) fn counters(&self) -> &[String] {
        self.counters
            .iter()
            .find(|(path, _)| path.is_empty())
            .map(|(_, includes)| includes.names.as_slice())
            .unwrap_or_default()
    }

    /// Port of `AllCounters`: every counter of the loaded documents.
    pub(crate) fn all_counters(&self) -> bool {
        self.counters
            .iter()
            .any(|(path, includes)| path.is_empty() && includes.all)
    }

    /// Whether any counters of the loaded documents are included.
    pub(crate) fn has_counters(&self) -> bool {
        self.counters.iter().any(|(path, _)| path.is_empty())
    }

    /// Port of `CountersToIncludeBySourcePath`.
    pub(crate) fn counters_by_source_path(&self) -> &[(String, CounterIncludes)] {
        &self.counters
    }

    /// Port of `TimeSeriesToInclude`: the time series of the loaded documents.
    pub(crate) fn time_series(&self) -> &[AbstractTimeSeriesRange] {
        self.time_series
            .iter()
            .find(|(alias, _)| alias.is_empty())
            .map(|(_, ranges)| ranges.as_slice())
            .unwrap_or_default()
    }

    /// Port of `TimeSeriesToIncludeBySourceAlias`.
    pub(crate) fn time_series_by_source_alias(&self) -> &[(String, Vec<AbstractTimeSeriesRange>)] {
        &self.time_series
    }

    /// Port of `CompareExchangeValuesToInclude`.
    pub(crate) fn compare_exchange_values(&self) -> impl ExactSizeIterator<Item = &String> {
        self.compare_exchange_values.iter()
    }

    /// Port of `RevisionsToIncludeByChangeVector`.
    pub(crate) fn revisions_by_change_vector(&self) -> impl ExactSizeIterator<Item = &String> {
        self.revisions_by_change_vector.iter()
    }

    /// Port of `RevisionsToIncludeByDateTime`.
    pub(crate) fn revisions_before(&self) -> Option<DateTime<Utc>> {
        self.revisions_before
    }

    /// Port of `IncludeTimeSeriesTags`.
    #[allow(dead_code, reason = "used by subscriptions")]
    pub(crate) fn time_series_tags(&self) -> bool {
        self.time_series_tags
    }

    /// Port of `IncludeTimeSeriesDocument`.
    #[allow(dead_code, reason = "used by subscriptions")]
    pub(crate) fn time_series_document(&self) -> bool {
        self.time_series_document
    }
}

fn add_case_insensitive(names: &mut Vec<String>, name: String) {
    if !names.iter().any(|n| n.eq_ignore_ascii_case(&name)) {
        names.push(name);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_includes_in_order() {
        let mut builder = IncludeBuilder::new()
            .include_documents("CompanyId")
            .include_documents("CompanyId")
            .include_counter("likes")
            .include_counters(["Likes", "dislikes"])
            .include_time_series("Heart Rate")
            .include_time_series_by_count("BP", TimeSeriesRangeType::Last, 3)
            .include_compare_exchange_value("Key")
            .include_revisions("ChangeVector")
            .include_revisions_before("2024-01-01T00:00:00Z".parse().unwrap());
        builder.validate().unwrap();
        assert_eq!(builder.documents().collect::<Vec<_>>(), ["CompanyId"]);
        assert_eq!(builder.counters(), ["likes", "dislikes"]);
        assert!(!builder.all_counters());
        assert_eq!(
            builder
                .time_series()
                .iter()
                .map(AbstractTimeSeriesRange::name)
                .collect::<Vec<_>>(),
            ["Heart Rate", "BP"]
        );
        assert_eq!(builder.compare_exchange_values().len(), 1);
        assert_eq!(builder.revisions_by_change_vector().len(), 1);
        assert!(builder.revisions_before().is_some());
    }

    #[test]
    fn reports_invalid_combinations_like_csharp() {
        let mut all_then_named = IncludeBuilder::new()
            .include_all_counters()
            .include_counter("likes");
        assert!(
            all_then_named
                .validate()
                .unwrap_err()
                .to_string()
                .contains("You cannot use Counter(name) after using AllCounters()")
        );

        let mut named_then_all = IncludeBuilder::new()
            .include_counter("likes")
            .include_all_counters();
        assert!(named_then_all.validate().is_err());

        let mut all_series_twice = IncludeBuilder::new()
            .include_time_series("Heart Rate")
            .include_all_time_series(None, None);
        assert!(
            all_series_twice
                .validate()
                .unwrap_err()
                .to_string()
                .contains("Cannot use 'IncludeAllTimeSeries' after")
        );

        let mut none_type = IncludeBuilder::new().include_time_series_by_time(
            "BP",
            TimeSeriesRangeType::None,
            TimeValue::from_minutes(5),
        );
        assert!(none_type.validate().is_err());

        let mut negative_count =
            IncludeBuilder::new().include_time_series_by_count("BP", TimeSeriesRangeType::Last, 0);
        assert!(negative_count.validate().is_err());

        let mut blank = IncludeBuilder::new().include_counter(" ");
        assert!(blank.validate().is_err());
        // The error is reported once.
        assert!(blank.validate().is_ok());
    }

    #[test]
    fn keeps_the_first_range_of_a_time_series() {
        let builder = IncludeBuilder::new()
            .include_time_series("BP")
            .include_time_series_by_count("bp", TimeSeriesRangeType::Last, 3);
        assert_eq!(builder.time_series().len(), 1);
        assert!(matches!(
            builder.time_series()[0],
            AbstractTimeSeriesRange::Range(_)
        ));
    }
}
