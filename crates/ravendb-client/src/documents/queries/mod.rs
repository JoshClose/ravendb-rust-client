//! Port of `Raven.Client.Documents.Queries`: the query types the session's query builder
//! ([`DocumentQuery`](crate::documents::session::DocumentQuery)) produces and reads.
//!
//! | C# | Rust |
//! |---|---|
//! | `IndexQuery`, `IndexQuery<T>`, `IndexQueryBase<T>` | [`IndexQuery`] |
//! | `QueryResult`, `QueryResult<TResult, TInclude>`, `QueryResultBase` | [`QueryResult`] |
//! | `QueryOperator`, `SearchOperator`, `ProjectionBehavior`, `GroupByMethod`, `GroupBy` | [`QueryOperator`], [`SearchOperator`], [`ProjectionBehavior`], [`GroupByMethod`], [`GroupBy`] |
//! | `QueryData` | [`QueryData`] |
//! | `HashCalculator` | [`IndexQuery::query_hash`] |
//! | `Highlighting.*`, `Explanation.*`, `Timings.*` | [`highlighting`], [`explanation`], [`timings`] |
//! | `Spatial.*`, `MoreLikeThis.*`, `Sorting.SorterDefinition` | [`spatial`], [`more_like_this`], [`sorting`] |
//! | `Facets.*`, `Suggestions.*` | [`facets`], [`suggestions`] |
//! | `QueryOperationOptions`, `IndexPatchOptions` | [`QueryOperationOptions`], [`IndexPatchOptions`] |
//!
//! Field names are passed as anything that converts into a [`FieldPath`] (`&str` does).

use crate::exceptions::{Error, Result};
use crate::serde::format_time_span;
use serde::Serialize;
use serde::ser::{SerializeMap, Serializer};
use serde_json::Value;
use std::time::Duration;

mod enums;
pub mod explanation;
pub mod facets;
mod field_path;
mod group_by;
pub(crate) mod hash_calculator;
pub mod highlighting;
pub mod more_like_this;
pub(crate) mod parameters;
mod query_data;
pub(crate) mod query_field_util;
mod query_result;
pub mod sorting;
pub mod spatial;
pub mod suggestions;
pub mod time_series;
pub mod timings;
pub mod vector;

pub use enums::{GroupByMethod, ProjectionBehavior, QueryOperator, SearchOperator};
pub use field_path::FieldPath;
pub use group_by::GroupBy;
pub use query_data::QueryData;
pub use query_result::QueryResult;

use hash_calculator::HashCalculator;
use parameters::ParameterValue;

/// Port of `IndexQuery` (with `IndexQuery<Parameters>`): an RQL query and its parameters.
///
/// ```
/// use ravendb_client::documents::queries::IndexQuery;
///
/// let query = IndexQuery::new("from Users where Name = $name").with_parameter("name", "John")?;
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct IndexQuery {
    /// Port of `Query`: the RQL text.
    pub query: String,
    /// Port of `QueryParameters`, in insertion order; `None` is written as `null`.
    pub query_parameters: Option<Vec<(String, Value)>>,
    /// Port of `WaitForNonStaleResults`.
    pub wait_for_non_stale_results: bool,
    /// Port of `WaitForNonStaleResultsTimeout`.
    pub wait_for_non_stale_results_timeout: Option<Duration>,
    /// Port of `SkipDuplicateChecking`.
    pub skip_duplicate_checking: bool,
    /// Port of `SkipStatistics`.
    pub skip_statistics: bool,
    /// Port of `Tag`: a tag of your choosing for the query. It isn't part of the JSON; the
    /// query commands, the lazy query operations and the
    /// [`QueryStreamCommand`](crate::documents::commands::QueryStreamCommand) send it as the
    /// `tag` query-string parameter (RavenDB 7.2). The by-query operations don't send it, as in C#.
    pub tag: Option<String>,
    /// Port of `ProjectionBehavior`: written only when set to something other than
    /// [`ProjectionBehavior::Default`].
    pub projection_behavior: Option<ProjectionBehavior>,
    /// Port of `DisableCaching`: don't use the HTTP cache for this query.
    pub disable_caching: bool,
    /// The .NET types of the parameters, for [`query_hash`](Self::query_hash).
    parameter_types: Vec<(String, ParameterValue)>,
}

impl IndexQuery {
    /// A query with no parameters.
    pub fn new(query: impl Into<String>) -> Self {
        Self {
            query: query.into(),
            ..Self::default()
        }
    }

    /// Adds the parameter `$name`.
    pub fn with_parameter(
        mut self,
        name: impl Into<String>,
        value: impl Serialize,
    ) -> Result<Self> {
        let value = parameters::to_parameter(&value)?;
        self.set_parameter(name.into(), value);
        Ok(self)
    }

    /// Sets a parameter from its typed value (replacing one of the same name).
    pub(crate) fn set_parameter(&mut self, name: String, value: ParameterValue) {
        let json = value.to_json();
        let parameters = self.query_parameters.get_or_insert_with(Vec::new);
        match parameters
            .iter_mut()
            .find(|(existing, _)| *existing == name)
        {
            Some((_, existing)) => *existing = json,
            None => parameters.push((name.clone(), json)),
        }
        match self
            .parameter_types
            .iter_mut()
            .find(|(existing, _)| *existing == name)
        {
            Some((_, existing)) => *existing = value,
            None => self.parameter_types.push((name, value)),
        }
    }

    /// Port of `IndexQuery.GetQueryHash`: the hash C# computes for the same query, which the
    /// client sends as `queryHash` and uses as the HTTP cache key.
    ///
    /// Parameters keep the .NET type of the Rust value they came from (`i32` hashes as an
    /// `int`, `i64` as a `long`, …); a parameter changed through
    /// [`query_parameters`](Self::query_parameters) directly is typed from its JSON.
    /// Object-valued parameters hash differently from C#'s, which only matters for caching.
    pub fn query_hash(&self) -> u64 {
        let mut hasher = HashCalculator::new();
        hasher.write_str(&self.query);
        hasher.write_bool(self.wait_for_non_stale_results);
        hasher.write_bool(self.skip_duplicate_checking);
        hasher.write_bool(self.skip_statistics);
        hasher.write_opt_i64(
            self.wait_for_non_stale_results_timeout
                .map(|timeout| i64::try_from(timeout.as_nanos() / 100).unwrap_or(i64::MAX)),
        );
        hasher.write_parameters(self.query_parameters.as_ref().map(|parameters| {
            parameters.iter().map(|(name, json)| {
                let typed = self
                    .parameter_types
                    .iter()
                    .find(|(typed_name, typed)| typed_name == name && typed.to_json() == *json)
                    .map(|(_, typed)| typed.clone())
                    .unwrap_or_else(|| ParameterValue::from_json(json));
                (name.as_str(), typed)
            })
        }));
        hasher.hash()
    }

    /// Port of `WaitForNonStaleResults` and `WaitForNonStaleResultsTimeout`.
    #[must_use]
    pub fn wait_for_non_stale_results(mut self, timeout: Option<Duration>) -> Self {
        self.wait_for_non_stale_results = true;
        self.wait_for_non_stale_results_timeout = timeout;
        self
    }
}

impl From<&str> for IndexQuery {
    fn from(query: &str) -> Self {
        Self::new(query)
    }
}

impl From<String> for IndexQuery {
    fn from(query: String) -> Self {
        Self::new(query)
    }
}

/// Port of `BlittableJsonTextWriterExtensions.WriteIndexQuery`: `Query`, the flags that are
/// set, then `QueryParameters` (written as `null` when absent).
impl Serialize for IndexQuery {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        struct Parameters<'a>(&'a [(String, Value)]);
        impl Serialize for Parameters<'_> {
            fn serialize<S: Serializer>(
                &self,
                serializer: S,
            ) -> std::result::Result<S::Ok, S::Error> {
                let mut map = serializer.serialize_map(Some(self.0.len()))?;
                for (name, value) in self.0 {
                    map.serialize_entry(name, value)?;
                }
                map.end()
            }
        }

        let mut map = serializer.serialize_map(None)?;
        map.serialize_entry("Query", &self.query)?;
        if self.wait_for_non_stale_results {
            map.serialize_entry("WaitForNonStaleResults", &true)?;
        }
        if let Some(timeout) = &self.wait_for_non_stale_results_timeout {
            map.serialize_entry("WaitForNonStaleResultsTimeout", &format_time_span(timeout))?;
        }
        if self.skip_duplicate_checking {
            map.serialize_entry("SkipDuplicateChecking", &true)?;
        }
        if self.skip_statistics {
            map.serialize_entry("SkipStatistics", &true)?;
        }
        map.serialize_entry(
            "QueryParameters",
            &self.query_parameters.as_deref().map(Parameters),
        )?;
        if let Some(behavior) = self
            .projection_behavior
            .filter(|behavior| *behavior != ProjectionBehavior::Default)
        {
            map.serialize_entry("ProjectionBehavior", behavior.as_str())?;
        }
        map.end()
    }
}

/// Port of `QueryOperationOptions`: how the server runs a delete-by-query or
/// patch-by-query operation.
#[derive(Debug, Clone, Default, PartialEq)]
#[non_exhaustive]
pub struct QueryOperationOptions {
    /// Port of `AllowStale`: run on a stale index instead of failing.
    pub allow_stale: bool,
    /// Port of `IgnoreMaxStepsForScript`.
    pub ignore_max_steps_for_script: bool,
    /// Port of `StaleTimeout`: how long to wait for the index to be non-stale.
    pub stale_timeout: Option<Duration>,
    max_ops_per_second: Option<i32>,
    /// Port of `RetrieveDetails`: return the affected ids in the result.
    pub retrieve_details: bool,
    /// Port of `IndexPatchOptions`.
    pub index_patch_options: Option<IndexPatchOptions>,
}

impl QueryOperationOptions {
    /// The defaults.
    pub fn new() -> Self {
        Self::default()
    }

    /// Port of `AllowStale`.
    #[must_use]
    pub fn allow_stale(mut self, allow_stale: bool) -> Self {
        self.allow_stale = allow_stale;
        self
    }

    /// Port of `StaleTimeout`.
    #[must_use]
    pub fn stale_timeout(mut self, timeout: Duration) -> Self {
        self.stale_timeout = Some(timeout);
        self
    }

    /// Port of `RetrieveDetails`.
    #[must_use]
    pub fn retrieve_details(mut self, retrieve_details: bool) -> Self {
        self.retrieve_details = retrieve_details;
        self
    }

    /// Port of `IgnoreMaxStepsForScript`.
    #[must_use]
    pub fn ignore_max_steps_for_script(mut self, ignore: bool) -> Self {
        self.ignore_max_steps_for_script = ignore;
        self
    }

    /// Port of `IndexPatchOptions`.
    #[must_use]
    pub fn index_patch_options(mut self, options: IndexPatchOptions) -> Self {
        self.index_patch_options = Some(options);
        self
    }

    /// Port of `MaxOpsPerSecond`: limits the operations per second. Fails if `value` isn't
    /// greater than 0, as C#'s setter does.
    pub fn max_ops_per_second(mut self, value: i32) -> Result<Self> {
        if value <= 0 {
            return Err(Error::invalid_operation(
                "MaxOpsPerSecond must be greater than 0",
            ));
        }
        self.max_ops_per_second = Some(value);
        Ok(self)
    }

    /// The limit set by [`max_ops_per_second`](Self::max_ops_per_second).
    pub fn max_ops_per_second_limit(&self) -> Option<i32> {
        self.max_ops_per_second
    }

    /// The query string the by-query commands share, in C#'s order (without
    /// `ignoreMaxStepsForScript`, which only patch-by-query sends, and the index options,
    /// which come last).
    pub(crate) fn append_common(&self, url: &mut String) {
        url.push_str("?allowStale=");
        url.push_str(dotnet_bool(self.allow_stale));
        url.push_str("&maxOpsPerSec=");
        if let Some(max) = self.max_ops_per_second {
            url.push_str(&max.to_string());
        }
        url.push_str("&details=");
        url.push_str(dotnet_bool(self.retrieve_details));
        if let Some(timeout) = &self.stale_timeout {
            url.push_str("&staleTimeout=");
            url.push_str(&format_time_span(timeout));
        }
    }

    /// Port of `PatchByQueryCommand.AppendIndexPatchOptions`.
    pub(crate) fn append_index_patch_options(&self, url: &mut String) {
        let Some(options) = &self.index_patch_options else {
            return;
        };
        url.push_str("&waitForIndexesTimeout=");
        url.push_str(&format_time_span(&options.wait_for_indexes_timeout));
        url.push_str("&throwOnTimeoutInWaitForIndexes=");
        url.push_str(dotnet_bool(options.throw_on_timeout_in_wait_for_indexes));
        for index in options.wait_for_specific_indexes.iter().flatten() {
            url.push_str("&waitForSpecificIndexes=");
            url.push_str(&crate::util::escape_data_string(index));
        }
    }
}

/// Port of `IndexPatchOptions`: after the operation, wait for the indexes to catch up.
#[derive(Debug, Clone, PartialEq)]
#[non_exhaustive]
pub struct IndexPatchOptions {
    /// Port of `WaitForIndexesTimeout` (15 seconds by default).
    pub wait_for_indexes_timeout: Duration,
    /// Port of `ThrowOnTimeoutInWaitForIndexes`.
    pub throw_on_timeout_in_wait_for_indexes: bool,
    /// Port of `WaitForSpecificIndexes`: only these indexes (all indexes when `None`).
    pub wait_for_specific_indexes: Option<Vec<String>>,
}

impl Default for IndexPatchOptions {
    fn default() -> Self {
        Self {
            wait_for_indexes_timeout: Duration::from_secs(15),
            throw_on_timeout_in_wait_for_indexes: false,
            wait_for_specific_indexes: None,
        }
    }
}

impl IndexPatchOptions {
    /// Port of `IndexPatchOptions(waitForIndexesTimeout)`.
    pub fn new(wait_for_indexes_timeout: Duration) -> Self {
        Self {
            wait_for_indexes_timeout,
            ..Self::default()
        }
    }

    /// Port of `ThrowOnTimeoutInWaitForIndexes`.
    #[must_use]
    pub fn throw_on_timeout(mut self, throw: bool) -> Self {
        self.throw_on_timeout_in_wait_for_indexes = throw;
        self
    }

    /// Port of `WaitForSpecificIndexes`.
    #[must_use]
    pub fn indexes<I, S>(mut self, indexes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.wait_for_specific_indexes = Some(indexes.into_iter().map(Into::into).collect());
        self
    }
}

fn dotnet_bool(value: bool) -> &'static str {
    if value { "True" } else { "False" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_queries_like_csharp() {
        assert_eq!(
            serde_json::to_string(&IndexQuery::new("from Users")).unwrap(),
            r#"{"Query":"from Users","QueryParameters":null}"#
        );
        let query = IndexQuery::new("from Users where Name = $name")
            .with_parameter("name", "John")
            .unwrap()
            .with_parameter("age", 3)
            .unwrap()
            .wait_for_non_stale_results(Some(Duration::from_secs(10)));
        assert_eq!(
            serde_json::to_string(&query).unwrap(),
            r#"{"Query":"from Users where Name = $name","WaitForNonStaleResults":true,"WaitForNonStaleResultsTimeout":"00:00:10","QueryParameters":{"name":"John","age":3}}"#
        );
        // The tag is a query-string parameter, not part of the JSON.
        let mut query = IndexQuery::new("from Users");
        query.tag = Some("dashboard".to_owned());
        assert_eq!(
            serde_json::to_string(&query).unwrap(),
            r#"{"Query":"from Users","QueryParameters":null}"#
        );
    }

    #[test]
    fn appends_options_like_csharp() {
        assert!(QueryOperationOptions::new().max_ops_per_second(0).is_err());
        let options = QueryOperationOptions::new()
            .allow_stale(true)
            .max_ops_per_second(100)
            .unwrap()
            .retrieve_details(true)
            .stale_timeout(Duration::from_secs(10))
            .index_patch_options(
                IndexPatchOptions::new(Duration::from_secs(30))
                    .throw_on_timeout(true)
                    .indexes(["Users/ByName", "a b"]),
            );
        let mut url = String::new();
        options.append_common(&mut url);
        options.append_index_patch_options(&mut url);
        assert_eq!(
            url,
            "?allowStale=True&maxOpsPerSec=100&details=True&staleTimeout=00:00:10&waitForIndexesTimeout=00:00:30&throwOnTimeoutInWaitForIndexes=True&waitForSpecificIndexes=Users%2FByName&waitForSpecificIndexes=a%20b"
        );
    }
}
