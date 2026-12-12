//! Ports of the include tokens (`CounterIncludesToken.cs`, `TimeSeriesIncludesToken.cs`,
//! `RevisionIncludesToken.cs`, `CompareExchangeValueIncludesToken.cs`) and of the tokens
//! written in the `include` clause alongside them (`HighlightingToken.cs`,
//! `ExplanationToken.cs`, `TimingsToken.cs`), plus `SuggestToken.cs`.

use super::write_field;
use crate::documents::operations::time_series::{AbstractTimeSeriesRange, TimeSeriesRangeType};
use crate::serde::format_date_time;
use chrono::{DateTime, Utc};

/// Port of `CounterIncludesToken`: `counters([path, ]'name')` or `counters([path])`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CounterIncludesToken {
    source_path: String,
    counter_name: Option<String>,
    all: bool,
}

impl CounterIncludesToken {
    /// Port of `CounterIncludesToken.Create`.
    pub(crate) fn create(source_path: impl Into<String>, counter_name: impl Into<String>) -> Self {
        Self {
            source_path: source_path.into(),
            counter_name: Some(counter_name.into()),
            all: false,
        }
    }

    /// Port of `CounterIncludesToken.All`.
    pub(crate) fn all(source_path: impl Into<String>) -> Self {
        Self {
            source_path: source_path.into(),
            counter_name: None,
            all: true,
        }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("counters(");
        if !self.source_path.is_empty() {
            writer.push_str(&self.source_path);
            if !self.all {
                writer.push_str(", ");
            }
        }
        if !self.all {
            writer.push('\'');
            writer.push_str(self.counter_name.as_deref().unwrap_or_default());
            writer.push('\'');
        }
        writer.push(')');
    }
}

/// Port of `TimeSeriesIncludesToken`: `timeseries([path, ]['name', ]range)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct TimeSeriesIncludesToken {
    source_path: String,
    range: AbstractTimeSeriesRange,
}

impl TimeSeriesIncludesToken {
    /// Port of `TimeSeriesIncludesToken.Create`.
    pub(crate) fn create(source_path: impl Into<String>, range: AbstractTimeSeriesRange) -> Self {
        Self {
            source_path: source_path.into(),
            range,
        }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("timeseries(");
        if !self.source_path.is_empty() {
            writer.push_str(&self.source_path);
            writer.push_str(", ");
        }
        if !self.range.name().is_empty() {
            writer.push('\'');
            writer.push_str(self.range.name());
            writer.push_str("', ");
        }
        match &self.range {
            AbstractTimeSeriesRange::Range(range) => {
                match &range.from {
                    Some(from) => {
                        writer.push('\'');
                        writer.push_str(&format_date_time(from));
                        writer.push_str("', ");
                    }
                    None => writer.push_str("null,"),
                }
                match &range.to {
                    Some(to) => {
                        writer.push('\'');
                        writer.push_str(&format_date_time(to));
                        writer.push('\'');
                    }
                    None => writer.push_str("null"),
                }
            }
            AbstractTimeSeriesRange::Time(range) => {
                // C# throws NotSupportedException for other range types; only `Last` exists.
                if range.range_type == TimeSeriesRangeType::Last {
                    writer.push_str("last(");
                }
                writer.push_str(&range.time.value().to_string());
                writer.push_str(", '");
                writer.push_str(range.time.unit().as_str());
                writer.push_str("')");
            }
            AbstractTimeSeriesRange::Count(range) => {
                if range.range_type == TimeSeriesRangeType::Last {
                    writer.push_str("last(");
                }
                writer.push_str(&range.count.to_string());
                writer.push(')');
            }
        }
        writer.push(')');
    }
}

/// Port of `RevisionIncludesToken`: `revisions('date')` or `revisions('path')`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct RevisionIncludesToken {
    date_time: Option<String>,
    path: Option<String>,
}

impl RevisionIncludesToken {
    /// Port of `RevisionIncludesToken.Create(DateTime)`.
    pub(crate) fn create_before(date_time: &DateTime<Utc>) -> Self {
        Self {
            date_time: Some(format_date_time(date_time)),
            path: None,
        }
    }

    /// Port of `RevisionIncludesToken.Create(string)`.
    pub(crate) fn create_path(path: impl Into<String>) -> Self {
        Self {
            date_time: None,
            path: Some(path.into()),
        }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("revisions('");
        if let Some(date_time) = &self.date_time {
            writer.push_str(date_time);
        } else if let Some(path) = self.path.as_deref().filter(|p| !p.is_empty()) {
            writer.push_str(path);
        }
        writer.push_str("')");
    }
}

/// Port of `CompareExchangeValueIncludesToken`: `cmpxchg('path')`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CompareExchangeValueIncludesToken {
    path: String,
}

impl CompareExchangeValueIncludesToken {
    pub(crate) fn create(path: impl Into<String>) -> Self {
        Self { path: path.into() }
    }

    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("cmpxchg('");
        writer.push_str(&self.path);
        writer.push_str("')");
    }
}

/// Port of `HighlightingToken`: `highlight(field,length,count[,$options])`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct HighlightingToken {
    pub(crate) field_name: String,
    pub(crate) fragment_length: i32,
    pub(crate) fragment_count: i32,
    pub(crate) options_parameter_name: Option<String>,
}

impl HighlightingToken {
    pub(crate) fn write_to(&self, writer: &mut String) {
        writer.push_str("highlight(");
        write_field(writer, &self.field_name);
        writer.push(',');
        writer.push_str(&self.fragment_length.to_string());
        writer.push(',');
        writer.push_str(&self.fragment_count.to_string());
        if let Some(options) = &self.options_parameter_name {
            writer.push_str(",$");
            writer.push_str(options);
        }
        writer.push(')');
    }
}

/// Port of `ExplanationToken`: `explanations([$options])`.
pub(crate) fn write_explanation_token(options_parameter_name: Option<&str>, writer: &mut String) {
    writer.push_str("explanations(");
    if let Some(options) = options_parameter_name {
        writer.push('$');
        writer.push_str(options);
    }
    writer.push(')');
}

/// Port of `TimingsToken`: `timings()`.
pub(crate) fn write_timings_token(writer: &mut String) {
    writer.push_str("timings()");
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::documents::operations::time_series::{
        TimeSeriesCountRange, TimeSeriesRange, TimeSeriesTimeRange,
    };
    use crate::util::TimeValue;

    fn text(write: impl FnOnce(&mut String)) -> String {
        let mut out = String::new();
        write(&mut out);
        out
    }

    #[test]
    fn include_tokens_write_like_csharp() {
        assert_eq!(
            text(|w| CounterIncludesToken::create("", "likes").write_to(w)),
            "counters('likes')"
        );
        let token = CounterIncludesToken::all("x");
        assert_eq!(text(|w| token.write_to(w)), "counters(x)");
        let token = CounterIncludesToken::create("x.Friend", "likes");
        assert_eq!(text(|w| token.write_to(w)), "counters(x.Friend, 'likes')");
        assert_eq!(
            text(
                |w| TimeSeriesIncludesToken::create("", TimeSeriesRange::new("Heart").into())
                    .write_to(w)
            ),
            "timeseries('Heart', null,null)"
        );
        assert_eq!(
            text(|w| TimeSeriesIncludesToken::create(
                "",
                AbstractTimeSeriesRange::Time(TimeSeriesTimeRange::new(
                    "Heart",
                    TimeValue::from_minutes(10),
                    TimeSeriesRangeType::Last
                ))
            )
            .write_to(w)),
            "timeseries('Heart', last(600, 'Second'))"
        );
        assert_eq!(
            text(|w| TimeSeriesIncludesToken::create(
                "",
                AbstractTimeSeriesRange::Count(TimeSeriesCountRange::new(
                    "Heart",
                    5,
                    TimeSeriesRangeType::Last
                ))
            )
            .write_to(w)),
            "timeseries('Heart', last(5))"
        );
        assert_eq!(
            text(|w| RevisionIncludesToken::create_path("Rev").write_to(w)),
            "revisions('Rev')"
        );
        assert_eq!(
            text(|w| CompareExchangeValueIncludesToken::create("Key").write_to(w)),
            "cmpxchg('Key')"
        );
    }
}
