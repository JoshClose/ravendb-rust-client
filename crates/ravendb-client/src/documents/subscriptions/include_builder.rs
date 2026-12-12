//! Port of the subscription side of `Raven.Client/Documents/Session/Loaders/IncludeBuilder.cs`
//! (`ISubscriptionIncludeBuilder<T>` and the parts of `IncludeBuilder<T>` it uses) and of the
//! include clause `DocumentSubscriptions.CreateSubscriptionOptionsFromGeneric` writes, with
//! the RQL tokens it uses (`CounterIncludesToken`, `TimeSeriesIncludesToken`,
//! `IncludesUtil.RequiresQuotes`, `QueryToken.IsKeyword`).
//!
//! The expression overloads (`IncludeDocuments(x => x.Supplier)`) aren't ported: paths are
//! strings. The load and query include builder is
//! [`session::IncludeBuilder`](crate::documents::session::IncludeBuilder).

use crate::constants;
use crate::exceptions::{Error, Result};
use crate::serde::format_date_time;
use crate::util::TimeValue;
use chrono::{DateTime, Utc};

pub use crate::documents::operations::time_series::TimeSeriesRangeType;

/// Port of `ISubscriptionIncludeBuilder<T>`: what a subscription created with
/// [`DocumentSubscriptions::create_for`](super::DocumentSubscriptions::create_for) sends along
/// with each document: related documents, counters and time series.
///
/// Invalid combinations (such as a counter after all counters) are reported when the
/// subscription is created, with C#'s messages.
///
/// ```
/// use ravendb_client::documents::subscriptions::{SubscriptionCreationOptions, TimeSeriesRangeType};
/// use ravendb_client::util::TimeValue;
///
/// let options = SubscriptionCreationOptions::new().includes(|include| {
///     include
///         .include_documents("Employee")
///         .include_counter("Likes")
///         .include_time_series("Heartrate", TimeSeriesRangeType::Last, TimeValue::from_minutes(10))
/// });
/// ```
#[derive(Debug, Clone, Default)]
pub struct SubscriptionIncludeBuilder {
    documents: Vec<String>,
    all_counters: bool,
    counters: Option<Vec<String>>,
    time_series: Vec<IncludedTimeSeries>,
    error: Option<BuilderError>,
}

#[derive(Debug, Clone)]
enum IncludedTimeSeries {
    Range {
        name: String,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    },
    Time {
        name: String,
        time: TimeValue,
    },
    Count {
        name: String,
        count: i32,
    },
}

impl IncludedTimeSeries {
    fn name(&self) -> &str {
        match self {
            Self::Range { name, .. } | Self::Time { name, .. } | Self::Count { name, .. } => name,
        }
    }
}

#[derive(Debug, Clone)]
enum BuilderError {
    InvalidOperation(String),
    InvalidArgument(String),
}

impl SubscriptionIncludeBuilder {
    /// Port of `IncludeDocuments(path)`: includes the documents whose ids are at `path` in
    /// each document (`doc.{path}` in the RQL).
    #[must_use]
    pub fn include_documents(mut self, path: impl Into<String>) -> Self {
        let path = path.into();
        if !self.documents.contains(&path) {
            self.documents.push(path);
        }
        self
    }

    /// Port of `IncludeCounter(name)`.
    #[must_use]
    pub fn include_counter(mut self, name: impl Into<String>) -> Self {
        let name = name.into();
        if name.trim().is_empty() {
            return self.fail(BuilderError::InvalidArgument(
                "Value cannot be null. (Parameter 'name')".to_owned(),
            ));
        }
        self = self.assert_not_all_counters();
        self.add_counter(name);
        self
    }

    /// Port of `IncludeCounters(names)`.
    #[must_use]
    pub fn include_counters<I, S>(mut self, names: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self = self.assert_not_all_counters();
        for name in names {
            let name = name.into();
            if name.trim().is_empty() {
                return self.fail(BuilderError::InvalidOperation(
                    "Counters(string[] names) : 'names' should not contain null or whitespace elements"
                        .to_owned(),
                ));
            }
            self.add_counter(name);
        }
        self
    }

    /// Port of `IncludeAllCounters()`.
    #[must_use]
    pub fn include_all_counters(mut self) -> Self {
        if self.counters.is_some() {
            return self.fail(BuilderError::InvalidOperation(
                "IIncludeBuilder : You cannot use AllCounters() after using Counter(string name) or Counters(string[] names)"
                    .to_owned(),
            ));
        }
        self.all_counters = true;
        self
    }

    /// Port of `IncludeTimeSeries(name, type, time)`: the entries of the time series `name`
    /// within `time` of its end (`range_type` must be [`TimeSeriesRangeType::Last`]).
    #[must_use]
    pub fn include_time_series(
        self,
        name: impl Into<String>,
        range_type: TimeSeriesRangeType,
        time: TimeValue,
    ) -> Self {
        self.include_by_time(name.into(), range_type, time)
    }

    /// Port of `IncludeTimeSeries(name, type, count)`: the last `count` entries of the time
    /// series `name` (`range_type` must be [`TimeSeriesRangeType::Last`]).
    #[must_use]
    pub fn include_time_series_by_count(
        self,
        name: impl Into<String>,
        range_type: TimeSeriesRangeType,
        count: i32,
    ) -> Self {
        self.include_by_count(name.into(), range_type, count)
    }

    /// Port of `IncludeTimeSeries(names, type, time)`.
    #[must_use]
    pub fn include_time_series_names<I, S>(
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
            self = self.include_by_time(name.into(), range_type, time.clone());
        }
        self
    }

    /// Port of `IncludeTimeSeries(names, type, count)`.
    #[must_use]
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
            self = self.include_by_count(name.into(), range_type, count);
        }
        self
    }

    /// Port of `IncludeAllTimeSeries(type, time)`.
    #[must_use]
    pub fn include_all_time_series(self, range_type: TimeSeriesRangeType, time: TimeValue) -> Self {
        self.include_by_time(constants::time_series::ALL.to_owned(), range_type, time)
    }

    /// Port of `IncludeAllTimeSeries(type, count)`.
    #[must_use]
    pub fn include_all_time_series_by_count(
        self,
        range_type: TimeSeriesRangeType,
        count: i32,
    ) -> Self {
        self.include_by_count(constants::time_series::ALL.to_owned(), range_type, count)
    }

    /// Port of `IncludeAllTimeSeries(from, to)`: the entries of every time series between
    /// two timestamps (both optional).
    #[must_use]
    pub fn include_all_time_series_between(
        mut self,
        from: Option<DateTime<Utc>>,
        to: Option<DateTime<Utc>>,
    ) -> Self {
        let name = constants::time_series::ALL.to_owned();
        self = self.assert_valid_time_series(&name);
        self.add_time_series(IncludedTimeSeries::Range { name, from, to });
        self
    }

    fn include_by_time(
        mut self,
        name: String,
        range_type: TimeSeriesRangeType,
        time: TimeValue,
    ) -> Self {
        self = self.assert_valid_time_series(&name);
        match range_type {
            TimeSeriesRangeType::None => {
                return self.fail(BuilderError::InvalidOperation(
                    "Time range type cannot be set to 'None' when time is specified.".to_owned(),
                ));
            }
            TimeSeriesRangeType::Last => {
                if time == TimeValue::default() {
                    return self.fail(BuilderError::InvalidOperation(
                        "Time range type cannot be set to 'Last' when time is not specified."
                            .to_owned(),
                    ));
                }
                if time.value() <= 0 {
                    return self.fail(BuilderError::InvalidOperation(
                        "Time range type cannot be set to 'Last' when time is negative or zero."
                            .to_owned(),
                    ));
                }
            }
        }
        self.add_time_series(IncludedTimeSeries::Time { name, time });
        self
    }

    fn include_by_count(
        mut self,
        name: String,
        range_type: TimeSeriesRangeType,
        count: i32,
    ) -> Self {
        self = self.assert_valid_time_series(&name);
        match range_type {
            TimeSeriesRangeType::None => {
                return self.fail(BuilderError::InvalidOperation(
                    "Time range type cannot be set to 'None' when count is specified.".to_owned(),
                ));
            }
            TimeSeriesRangeType::Last => {
                if count <= 0 {
                    return self.fail(BuilderError::InvalidArgument(
                        "count have to be positive.".to_owned(),
                    ));
                }
            }
        }
        self.add_time_series(IncludedTimeSeries::Count { name, count });
        self
    }

    /// Port of `AssertValid(alias, name)`.
    fn assert_valid_time_series(self, name: &str) -> Self {
        if name.trim().is_empty() {
            return self.fail(BuilderError::InvalidArgument(
                "Value cannot be null. (Parameter 'name')".to_owned(),
            ));
        }
        if !self.time_series.is_empty() {
            if name == constants::time_series::ALL {
                return self.fail(BuilderError::InvalidOperation(
                    "IIncludeBuilder : Cannot use 'IncludeAllTimeSeries' after using 'IncludeTimeSeries' or 'IncludeAllTimeSeries'."
                        .to_owned(),
                ));
            }
            if self
                .time_series
                .iter()
                .any(|range| range.name() == constants::time_series::ALL)
            {
                return self.fail(BuilderError::InvalidOperation(
                    "IIncludeBuilder : Cannot use 'IncludeTimeSeries' or 'IncludeAllTimeSeries' after using 'IncludeAllTimeSeries'."
                        .to_owned(),
                ));
            }
        }
        self
    }

    /// Port of `AssertNotAllAndAddNewEntryIfNeeded`.
    fn assert_not_all_counters(mut self) -> Self {
        if self.all_counters {
            return self.fail(BuilderError::InvalidOperation(
                "IIncludeBuilder : You cannot use Counter(name) after using AllCounters() "
                    .to_owned(),
            ));
        }
        self.counters.get_or_insert_with(Vec::new);
        self
    }

    /// C# keeps counter names in a case-insensitive set.
    fn add_counter(&mut self, name: String) {
        let counters = self.counters.get_or_insert_with(Vec::new);
        if !counters.iter().any(|c| c.eq_ignore_ascii_case(&name)) {
            counters.push(name);
        }
    }

    /// C# keeps the ranges in a set keyed by name, case-insensitively
    /// (`AbstractTimeSeriesRangeComparer`); the first one for a name wins.
    fn add_time_series(&mut self, range: IncludedTimeSeries) {
        if !self
            .time_series
            .iter()
            .any(|r| r.name().to_lowercase() == range.name().to_lowercase())
        {
            self.time_series.push(range);
        }
    }

    fn fail(mut self, error: BuilderError) -> Self {
        self.error.get_or_insert(error);
        self
    }

    /// Appends the include clause to `query`, as `CreateSubscriptionOptionsFromGeneric`
    /// does. C# starts it with `Environment.NewLine`; this uses `\n` on every platform.
    pub(crate) fn write_to(&self, query: &mut String) -> Result<()> {
        if let Some(error) = &self.error {
            return Err(match error.clone() {
                BuilderError::InvalidOperation(message) => Error::invalid_operation(message),
                BuilderError::InvalidArgument(message) => Error::invalid_argument(message),
            });
        }
        let mut added = 0;
        let separate = |query: &mut String, added: &mut usize| {
            if *added == 0 {
                query.push_str("\ninclude ");
            } else {
                query.push(',');
            }
            *added += 1;
        };
        for path in &self.documents {
            separate(query, &mut added);
            let include = format!("doc.{path}");
            if let Some(escaped) = requires_quotes(&include) {
                query.push('\'');
                query.push_str(&escaped);
                query.push('\'');
            } else if is_keyword(&include) {
                query.push_str(&format!("'{include}'"));
            } else {
                query.push_str(&include);
            }
        }
        if self.all_counters {
            separate(query, &mut added);
            query.push_str("counters()");
        } else if let Some(counters) = &self.counters {
            for name in counters {
                separate(query, &mut added);
                query.push_str(&format!("counters('{name}')"));
            }
        }
        for range in &self.time_series {
            separate(query, &mut added);
            write_time_series(query, range);
        }
        Ok(())
    }
}

/// Port of `TimeSeriesIncludesToken.WriteTo` with an empty source path.
fn write_time_series(query: &mut String, range: &IncludedTimeSeries) {
    query.push_str("timeseries(");
    if !range.name().is_empty() {
        query.push_str(&format!("'{}', ", range.name()));
    }
    match range {
        IncludedTimeSeries::Range { from, to, .. } => {
            match from {
                Some(from) => query.push_str(&format!("'{}', ", format_date_time(from))),
                None => query.push_str("null,"),
            }
            match to {
                Some(to) => query.push_str(&format!("'{}'", format_date_time(to))),
                None => query.push_str("null"),
            }
        }
        IncludedTimeSeries::Time { time, .. } => {
            query.push_str(&format!("last({}, '{}')", time.value(), time.unit()));
        }
        IncludedTimeSeries::Count { count, .. } => {
            query.push_str(&format!("last({count})"));
        }
    }
    query.push(')');
}

/// Port of `IncludesUtil.RequiresQuotes`: the include, escaped, when it has characters other
/// than letters, digits, `_` and `.`.
fn requires_quotes(include: &str) -> Option<String> {
    include
        .chars()
        .any(|c| !c.is_alphanumeric() && c != '_' && c != '.')
        .then(|| include.replace('\'', "\\'"))
}

/// Port of `QueryToken.IsKeyword` (`RqlKeywords`, case-insensitive).
fn is_keyword(field: &str) -> bool {
    const KEYWORDS: [&str; 8] = [
        "as", "select", "where", "load", "group", "order", "include", "filter",
    ];
    KEYWORDS.iter().any(|k| k.eq_ignore_ascii_case(field))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn rql(builder: SubscriptionIncludeBuilder) -> Result<String> {
        let mut query = "from 'Orders' as doc".to_owned();
        builder.write_to(&mut query)?;
        Ok(query)
    }

    #[test]
    fn writes_document_includes_like_csharp() {
        let query = rql(SubscriptionIncludeBuilder::default()
            .include_documents("Company")
            .include_documents("Lines[].Product")
            .include_documents("Company"))
        .unwrap();
        assert_eq!(
            query,
            "from 'Orders' as doc\ninclude doc.Company,'doc.Lines[].Product'"
        );
    }

    #[test]
    fn writes_counter_includes_like_csharp() {
        let query = rql(SubscriptionIncludeBuilder::default()
            .include_documents("Company")
            .include_counter("Likes")
            .include_counters(["likes", "Dislikes"]))
        .unwrap();
        assert_eq!(
            query,
            "from 'Orders' as doc\ninclude doc.Company,counters('Likes'),counters('Dislikes')"
        );
        let all = rql(SubscriptionIncludeBuilder::default().include_all_counters()).unwrap();
        assert_eq!(all, "from 'Orders' as doc\ninclude counters()");
    }

    #[test]
    fn writes_time_series_includes_like_csharp() {
        let query = rql(SubscriptionIncludeBuilder::default()
            .include_time_series(
                "StockPrice",
                TimeSeriesRangeType::Last,
                TimeValue::from_minutes(10),
            )
            .include_time_series_by_count("Heartrate", TimeSeriesRangeType::Last, 5)
            .include_time_series_by_count("heartrate", TimeSeriesRangeType::Last, 7))
        .unwrap();
        assert_eq!(
            query,
            "from 'Orders' as doc\ninclude timeseries('StockPrice', last(600, 'Second')),timeseries('Heartrate', last(5))"
        );
        let from = Utc.with_ymd_and_hms(2024, 1, 2, 3, 4, 5).unwrap();
        let between =
            rql(SubscriptionIncludeBuilder::default()
                .include_all_time_series_between(Some(from), None))
            .unwrap();
        assert_eq!(
            between,
            "from 'Orders' as doc\ninclude timeseries('@all_timeseries', '2024-01-02T03:04:05.0000000Z', null)"
        );
        let open =
            rql(SubscriptionIncludeBuilder::default().include_all_time_series_between(None, None))
                .unwrap();
        assert!(open.ends_with("timeseries('@all_timeseries', null,null)"));
        let months = rql(SubscriptionIncludeBuilder::default()
            .include_all_time_series(TimeSeriesRangeType::Last, TimeValue::from_months(2)))
        .unwrap();
        assert!(months.ends_with("timeseries('@all_timeseries', last(2, 'Month'))"));
    }

    #[test]
    fn reports_invalid_combinations_with_csharp_messages() {
        let error = rql(SubscriptionIncludeBuilder::default()
            .include_all_counters()
            .include_counter("x"))
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "IIncludeBuilder : You cannot use Counter(name) after using AllCounters() "
        );
        let error = rql(SubscriptionIncludeBuilder::default()
            .include_counter("x")
            .include_all_counters())
        .unwrap_err();
        assert!(error.to_string().contains("You cannot use AllCounters()"));
        let error = rql(SubscriptionIncludeBuilder::default().include_time_series(
            "a",
            TimeSeriesRangeType::None,
            TimeValue::from_minutes(1),
        ))
        .unwrap_err();
        assert_eq!(
            error.to_string(),
            "Time range type cannot be set to 'None' when time is specified."
        );
        let error = rql(
            SubscriptionIncludeBuilder::default().include_time_series_by_count(
                "a",
                TimeSeriesRangeType::Last,
                0,
            ),
        )
        .unwrap_err();
        assert!(matches!(error, Error::InvalidArgument { .. }));
        let error = rql(SubscriptionIncludeBuilder::default()
            .include_time_series_by_count("a", TimeSeriesRangeType::Last, 1)
            .include_all_time_series_by_count(TimeSeriesRangeType::Last, 1))
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("Cannot use 'IncludeAllTimeSeries' after")
        );
        let error = rql(SubscriptionIncludeBuilder::default()
            .include_all_time_series_by_count(TimeSeriesRangeType::Last, 1)
            .include_time_series_by_count("a", TimeSeriesRangeType::Last, 1))
        .unwrap_err();
        assert!(
            error
                .to_string()
                .contains("after using 'IncludeAllTimeSeries'")
        );
    }

    #[test]
    fn quotes_keywords_and_special_paths() {
        assert_eq!(requires_quotes("doc.a b"), Some("doc.a b".to_owned()));
        assert_eq!(requires_quotes("doc.it's"), Some("doc.it\\'s".to_owned()));
        assert_eq!(requires_quotes("doc.Name"), None);
        assert!(is_keyword("Select"));
        assert!(!is_keyword("doc.select"));
    }
}
