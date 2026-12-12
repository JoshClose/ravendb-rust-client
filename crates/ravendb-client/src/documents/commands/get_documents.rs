//! Port of `Raven.Client/Documents/Commands/GetDocumentsCommand.cs` and
//! `GetDocumentsResult.cs`.

use crate::constants;
use crate::documents::operations::time_series::AbstractTimeSeriesRange;
use crate::documents::session::TransactionMode;
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::escape_data_string;
use bytes::Bytes;
use chrono::{DateTime, Utc};
use http::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt::Write as _;

/// Port of `GetDocumentsResult`: the documents and what was included with them.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[non_exhaustive]
pub struct GetDocumentsResult {
    /// Included documents by id.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub includes: Map<String, Value>,
    /// The documents, each with its `@metadata`; `null` for ids that don't exist.
    #[serde(
        default,
        deserialize_with = "crate::http::server_node::null_as_default"
    )]
    pub results: Vec<Value>,
    /// Included counters.
    #[serde(default)]
    pub counter_includes: Option<Value>,
    /// Included revisions.
    #[serde(default)]
    pub revision_includes: Option<Value>,
    /// Included time series.
    #[serde(default)]
    pub time_series_includes: Option<Value>,
    /// Included compare-exchange values.
    #[serde(default)]
    pub compare_exchange_value_includes: Option<Value>,
}

/// What the command loads.
#[derive(Debug, Clone)]
enum Target {
    /// `GetDocumentsCommand(conventions, id, …)`.
    Id(String),
    /// `GetDocumentsCommand(conventions, ids, …)`.
    Ids(Vec<String>),
    /// `GetDocumentsCommand(conventions, startWith, startAfter, matches, exclude, …)`.
    StartsWith {
        prefix: String,
        start_after: Option<String>,
        matches: Option<String>,
        exclude: Option<String>,
    },
    /// `GetDocumentsCommand(start, pageSize)`: every document, a page at a time.
    Page,
}

/// `GET /databases/{db}/docs`: loads documents by id, by several ids, by id prefix, or a page
/// of all documents. The result is `None` when the server answers 404 (a single id that
/// doesn't exist); missing ids among several come back as `null` entries in
/// [`results`](GetDocumentsResult::results).
///
/// When the ids of a multi-id load add up to 1024 characters or more, the command sends
/// them in a `POST` body instead of the query string, as C# does.
///
/// ```
/// use ravendb_client::documents::commands::GetDocumentsCommand;
///
/// let by_id = GetDocumentsCommand::new("users/1").includes(["CompanyId"]);
/// let by_ids = GetDocumentsCommand::with_ids(["users/1", "users/2"])?.metadata_only(true);
/// let by_prefix = GetDocumentsCommand::starts_with("users/", 0, 25).matches("j*");
/// # Ok::<(), ravendb_client::Error>(())
/// ```
#[derive(Debug, Clone)]
pub struct GetDocumentsCommand {
    target: Target,
    start: Option<i32>,
    page_size: Option<i32>,
    includes: Vec<String>,
    metadata_only: bool,
    counters: Vec<String>,
    include_all_counters: bool,
    time_series_includes: Vec<AbstractTimeSeriesRange>,
    revisions_include_by_change_vector: Vec<String>,
    revisions_include_by_date_time: Option<DateTime<Utc>>,
    compare_exchange_value_includes: Vec<String>,
    transaction_mode: TransactionMode,
    result: Option<GetDocumentsResult>,
}

impl GetDocumentsCommand {
    fn with_target(target: Target) -> Self {
        Self {
            target,
            start: None,
            page_size: None,
            includes: Vec::new(),
            metadata_only: false,
            counters: Vec::new(),
            include_all_counters: false,
            time_series_includes: Vec::new(),
            revisions_include_by_change_vector: Vec::new(),
            revisions_include_by_date_time: None,
            compare_exchange_value_includes: Vec::new(),
            transaction_mode: TransactionMode::SingleNode,
            result: None,
        }
    }

    /// Port of `GetDocumentsCommand(conventions, string id, includes, metadataOnly)`: loads
    /// one document.
    pub fn new(id: impl Into<String>) -> Self {
        Self::with_target(Target::Id(id.into()))
    }

    /// Port of `GetDocumentsCommand(conventions, string[] ids, includes, metadataOnly)`:
    /// loads several documents. Duplicate ids are sent once. Fails with
    /// [`Error::InvalidArgument`] when `ids` is empty, as C# does.
    pub fn with_ids<I, S>(ids: I) -> Result<Self>
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        let ids: Vec<String> = ids.into_iter().map(Into::into).collect();
        if ids.is_empty() {
            return Err(Error::invalid_argument("ids"));
        }
        Ok(Self::with_target(Target::Ids(ids)))
    }

    /// Port of `GetDocumentsCommand(conventions, startWith, startAfter, matches, exclude,
    /// start, pageSize, metadataOnly)`: loads documents whose ids start with `prefix`, a page
    /// at a time. Narrow the match with [`matches`](Self::matches),
    /// [`exclude`](Self::exclude) and [`start_after`](Self::start_after).
    pub fn starts_with(prefix: impl Into<String>, start: i32, page_size: i32) -> Self {
        let mut command = Self::with_target(Target::StartsWith {
            prefix: prefix.into(),
            start_after: None,
            matches: None,
            exclude: None,
        });
        command.start = Some(start);
        command.page_size = Some(page_size);
        command
    }

    /// Port of `GetDocumentsCommand(int start, int pageSize)`: a page of all documents.
    pub fn page(start: i32, page_size: i32) -> Self {
        let mut command = Self::with_target(Target::Page);
        command.start = Some(start);
        command.page_size = Some(page_size);
        command
    }

    /// Also loads the documents referenced by these paths (C#'s `includes`).
    pub fn includes<I, S>(mut self, includes: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.includes = includes.into_iter().map(Into::into).collect();
        self
    }

    /// Loads only the metadata (C#'s `metadataOnly`).
    pub fn metadata_only(mut self, metadata_only: bool) -> Self {
        self.metadata_only = metadata_only;
        self
    }

    /// Only ids matching these wildcards (`*` and `?`, several separated by `|`); for
    /// [`starts_with`](Self::starts_with) loads (C#'s `matches`).
    pub fn matches(mut self, matches: impl Into<String>) -> Self {
        if let Target::StartsWith { matches: m, .. } = &mut self.target {
            *m = Some(matches.into());
        }
        self
    }

    /// Skip ids matching these wildcards; for [`starts_with`](Self::starts_with) loads (C#'s
    /// `exclude`).
    pub fn exclude(mut self, exclude: impl Into<String>) -> Self {
        if let Target::StartsWith { exclude: e, .. } = &mut self.target {
            *e = Some(exclude.into());
        }
        self
    }

    /// Start after this id; for [`starts_with`](Self::starts_with) loads (C#'s
    /// `startAfter`).
    pub fn start_after(mut self, start_after: impl Into<String>) -> Self {
        if let Target::StartsWith { start_after: s, .. } = &mut self.target {
            *s = Some(start_after.into());
        }
        self
    }

    /// Includes these counters of the loaded documents (C#'s `counterIncludes`).
    pub fn counter_includes<I, S>(mut self, counters: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.counters = counters.into_iter().map(Into::into).collect();
        self
    }

    /// Includes all counters of the loaded documents (C#'s `includeAllCounters`); takes
    /// precedence over [`counter_includes`](Self::counter_includes).
    pub fn include_all_counters(mut self, include_all_counters: bool) -> Self {
        self.include_all_counters = include_all_counters;
        self
    }

    /// Includes these time-series ranges of the loaded documents (C#'s `timeSeriesIncludes`).
    pub fn time_series_includes<I>(mut self, ranges: I) -> Self
    where
        I: IntoIterator<Item = AbstractTimeSeriesRange>,
    {
        self.time_series_includes = ranges.into_iter().collect();
        self
    }

    /// Includes the revisions with these change vectors (C#'s
    /// `revisionsIncludesByChangeVector`).
    pub fn revisions_include_by_change_vector<I, S>(mut self, change_vectors: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.revisions_include_by_change_vector =
            change_vectors.into_iter().map(Into::into).collect();
        self
    }

    /// Includes the revision of each document as it was at this time (C#'s
    /// `revisionIncludeByDateTimeBefore`).
    pub fn revisions_include_before(mut self, before: DateTime<Utc>) -> Self {
        self.revisions_include_by_date_time = Some(before);
        self
    }

    /// Includes these compare-exchange values (C#'s `compareExchangeValueIncludes`).
    pub fn compare_exchange_value_includes<I, S>(mut self, keys: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.compare_exchange_value_includes = keys.into_iter().map(Into::into).collect();
        self
    }

    /// Port of `SetTransactionMode`, used by cluster-wide sessions.
    pub(crate) fn set_transaction_mode(&mut self, mode: TransactionMode) {
        self.transaction_mode = mode;
    }
}

/// The body of the `POST` fallback (`{"Ids":[…]}`).
#[derive(Serialize)]
struct IdsBody<'a> {
    #[serde(rename = "Ids")]
    ids: &'a [&'a str],
}

/// Port of `GetDocumentsCommand.PrepareRequestWithMultipleIds`: appends the ids to the query
/// string, or switches to `POST` with a `loadHash` when they add up to 1024 characters or
/// more (the HTTP cache keys the POST by that hash).
pub(crate) fn prepare_request_with_multiple_ids(
    url: &mut String,
    request: &mut RavenRequest,
    ids: &[String],
) -> Result<()> {
    // C# collects the ids in a HashSet, which enumerates in insertion order when nothing is
    // removed.
    let mut unique: Vec<&str> = Vec::with_capacity(ids.len());
    for id in ids {
        if !unique.contains(&id.as_str()) {
            unique.push(id);
        }
    }
    // C# sums `string.Length`, which counts UTF-16 code units.
    let length: usize = unique.iter().map(|id| id.encode_utf16().count()).sum();
    if length < 1024 {
        for id in &unique {
            url.push_str("&id=");
            url.push_str(&escape_data_string(id));
        }
    } else {
        let _ = write!(url, "&loadHash={}", calculate_hash(&unique));
        request.method = Method::POST;
        let body = serde_json::to_vec(&IdsBody { ids: &unique })
            .map_err(|e| Error::serialization("the ids", e))?;
        request.body = Some(RequestBody::Json(Bytes::from(body)));
    }
    Ok(())
}

/// Port of `GetDocumentsCommand.CalculateHash`: XXHash64 (seed 0) over each id's UTF-16
/// code units in little-endian order, as `HashCalculator.Write(string)` copies them.
fn calculate_hash(ids: &[&str]) -> u64 {
    let mut buffer = Vec::new();
    for id in ids {
        for unit in id.encode_utf16() {
            buffer.extend_from_slice(&unit.to_le_bytes());
        }
    }
    xxhash_rust::xxh64::xxh64(&buffer, 0)
}

impl RavenCommand for GetDocumentsCommand {
    type Result = Option<GetDocumentsResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let mut url = format!("{}/databases/{}/docs?", node.url, node.database);

        if self.transaction_mode == TransactionMode::ClusterWide {
            url.push_str("&txMode=ClusterWide");
        }
        if let Some(start) = self.start {
            let _ = write!(url, "&start={start}");
        }
        if let Some(page_size) = self.page_size {
            let _ = write!(url, "&pageSize={page_size}");
        }
        if self.metadata_only {
            url.push_str("&metadataOnly=true");
        }

        if let Target::StartsWith {
            prefix,
            start_after,
            matches,
            exclude,
        } = &self.target
        {
            url.push_str("&startsWith=");
            url.push_str(&escape_data_string(prefix));
            if let Some(matches) = matches {
                url.push_str("&matches=");
                url.push_str(&escape_data_string(matches));
            }
            if let Some(exclude) = exclude {
                url.push_str("&exclude=");
                url.push_str(&escape_data_string(exclude));
            }
            if let Some(start_after) = start_after {
                url.push_str("&startAfter=");
                url.push_str(&escape_data_string(start_after));
            }
        }

        for include in &self.includes {
            url.push_str("&include=");
            url.push_str(&escape_data_string(include));
        }

        if self.include_all_counters {
            url.push_str("&counter=");
            url.push_str(&escape_data_string(constants::counters::ALL));
        } else {
            for counter in &self.counters {
                url.push_str("&counter=");
                url.push_str(&escape_data_string(counter));
            }
        }

        for range in &self.time_series_includes {
            write_time_series_include(&mut url, range);
        }

        for change_vector in &self.revisions_include_by_change_vector {
            url.push_str("&revisions=");
            url.push_str(&escape_data_string(change_vector));
        }
        if let Some(before) = &self.revisions_include_by_date_time {
            url.push_str("&revisionsBefore=");
            url.push_str(&escape_data_string(&crate::serde::format_date_time(before)));
        }

        for key in &self.compare_exchange_value_includes {
            url.push_str("&cmpxchg=");
            url.push_str(&escape_data_string(key));
        }

        let mut request = RavenRequest::get(String::new());
        match &self.target {
            Target::Id(id) => {
                url.push_str("&id=");
                url.push_str(&escape_data_string(id));
            }
            Target::Ids(ids) => prepare_request_with_multiple_ids(&mut url, &mut request, ids)?,
            Target::StartsWith { .. } | Target::Page => {}
        }
        request.url = url;
        Ok(request)
    }

    fn set_response(&mut self, response: Option<&[u8]>, _from_cache: bool) -> Result<()> {
        self.result = match response {
            None => None,
            Some(body) => Some(
                serde_json::from_slice(body)
                    .map_err(|e| Error::deserialization("the documents", e))?,
            ),
        };
        Ok(())
    }

    fn into_result(self) -> Option<GetDocumentsResult> {
        self.result
    }
}

/// Port of the time-series include part of `CreateRequest` (dates are written unescaped, as
/// C# writes them).
fn write_time_series_include(url: &mut String, range: &AbstractTimeSeriesRange) {
    match range {
        AbstractTimeSeriesRange::Range(range) => {
            url.push_str("&timeseries=");
            url.push_str(&escape_data_string(&range.name));
            url.push_str("&from=");
            if let Some(from) = &range.from {
                url.push_str(&crate::serde::format_date_time(from));
            }
            url.push_str("&to=");
            if let Some(to) = &range.to {
                url.push_str(&crate::serde::format_date_time(to));
            }
        }
        AbstractTimeSeriesRange::Time(range) => {
            url.push_str("&timeseriestime=");
            url.push_str(&escape_data_string(&range.name));
            url.push_str("&timeType=");
            url.push_str(&escape_data_string(range.range_type.as_str()));
            let _ = write!(url, "&timeValue={}", range.time.value());
            url.push_str("&timeUnit=");
            url.push_str(&escape_data_string(range.time.unit().as_str()));
        }
        AbstractTimeSeriesRange::Count(range) => {
            url.push_str("&timeseriescount=");
            url.push_str(&escape_data_string(&range.name));
            url.push_str("&countType=");
            url.push_str(&escape_data_string(range.range_type.as_str()));
            let _ = write!(url, "&countValue={}", range.count);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> ServerNode {
        ServerNode::new("http://127.0.0.1:8080", "db")
    }

    #[test]
    fn builds_the_url_like_csharp() {
        let request = GetDocumentsCommand::new("users/1 é")
            .includes(["Address.City", "Friends[]"])
            .metadata_only(true)
            .create_request(&node())
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?&metadataOnly=true&include=Address.City&include=Friends%5B%5D&id=users%2F1%20%C3%A9"
        );
        assert!(request.body.is_none());
    }

    #[test]
    fn several_ids_are_deduplicated_in_order() {
        let request = GetDocumentsCommand::with_ids(["users/1", "users/2", "users/1", "a b/ü"])
            .unwrap()
            .includes(["Company"])
            .create_request(&node())
            .unwrap();
        assert_eq!(request.method, http::Method::GET);
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?&include=Company&id=users%2F1&id=users%2F2&id=a%20b%2F%C3%BC"
        );
        assert!(GetDocumentsCommand::with_ids(Vec::<String>::new()).is_err());
    }

    #[test]
    fn long_id_lists_switch_to_post() {
        let short = GetDocumentsCommand::with_ids(["a".repeat(1023)])
            .unwrap()
            .create_request(&node())
            .unwrap();
        assert_eq!(short.method, http::Method::GET);

        let long = GetDocumentsCommand::with_ids(["a".repeat(1024)])
            .unwrap()
            .create_request(&node())
            .unwrap();
        assert_eq!(long.method, http::Method::POST);
        assert!(long.url.contains("/docs?&loadHash="), "{}", long.url);
        let body = long.body.unwrap();
        assert_eq!(
            &body.as_bytes()[..],
            format!("{{\"Ids\":[\"{}\"]}}", "a".repeat(1024)).as_bytes()
        );
    }

    #[test]
    fn starts_with_and_paging() {
        let request = GetDocumentsCommand::starts_with("users/", 10, 25)
            .start_after("users/5")
            .matches("j*|k?")
            .exclude("x*")
            .metadata_only(true)
            .create_request(&node())
            .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?&start=10&pageSize=25&metadataOnly=true&startsWith=users%2F&matches=j%2A%7Ck%3F&exclude=x%2A&startAfter=users%2F5"
        );
        let request = GetDocumentsCommand::page(0, 25)
            .create_request(&node())
            .unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?&start=0&pageSize=25"
        );
    }

    #[test]
    fn extension_includes_and_transaction_mode() {
        let mut command = GetDocumentsCommand::with_ids(["users/1"])
            .unwrap()
            .includes(["Company"])
            .counter_includes(["likes", "dis likes"])
            .revisions_include_by_change_vector(["A:1-x"])
            .revisions_include_before("2024-01-02T03:04:05.1234567Z".parse().unwrap())
            .compare_exchange_value_includes(["key/1"])
            .metadata_only(true);
        command.set_transaction_mode(TransactionMode::ClusterWide);
        assert_eq!(
            command.create_request(&node()).unwrap().url,
            "http://127.0.0.1:8080/databases/db/docs?&txMode=ClusterWide&metadataOnly=true&include=Company&counter=likes&counter=dis%20likes&revisions=A%3A1-x&revisionsBefore=2024-01-02T03%3A04%3A05.1234567Z&cmpxchg=key%2F1&id=users%2F1"
        );
        let all = GetDocumentsCommand::with_ids(["users/1"])
            .unwrap()
            .counter_includes(["ignored"])
            .include_all_counters(true);
        assert_eq!(
            all.create_request(&node()).unwrap().url,
            "http://127.0.0.1:8080/databases/db/docs?&counter=%40all_counters&id=users%2F1"
        );
    }

    #[test]
    fn writes_time_series_includes_as_csharp_does() {
        use crate::documents::operations::time_series::{
            TimeSeriesCountRange, TimeSeriesRange, TimeSeriesRangeType, TimeSeriesTimeRange,
        };
        use crate::util::TimeValue;
        let from: DateTime<Utc> = "2024-01-02T03:04:05Z".parse().unwrap();
        let command = GetDocumentsCommand::new("users/1")
            .counter_includes(["likes"])
            .time_series_includes([
                TimeSeriesRange::new("Heart Rate").from(from).into(),
                AbstractTimeSeriesRange::Time(TimeSeriesTimeRange::new(
                    "BP",
                    TimeValue::from_minutes(10),
                    TimeSeriesRangeType::Last,
                )),
                AbstractTimeSeriesRange::Count(TimeSeriesCountRange::new(
                    "@all_timeseries",
                    3,
                    TimeSeriesRangeType::Last,
                )),
            ])
            .revisions_include_by_change_vector(["cv"]);
        let request = command.create_request(&node()).unwrap();
        assert_eq!(
            request.url,
            "http://127.0.0.1:8080/databases/db/docs?&counter=likes&timeseries=Heart%20Rate&from=2024-01-02T03:04:05.0000000Z&to=&timeseriestime=BP&timeType=Last&timeValue=600&timeUnit=Second&timeseriescount=%40all_timeseries&countType=Last&countValue=3&revisions=cv&id=users%2F1"
        );
    }

    #[test]
    fn reads_results_and_not_found() {
        let mut command = GetDocumentsCommand::new("users/1");
        command
            .set_response(
                Some(br#"{"Results":[{"Name":"John","@metadata":{"@id":"users/1","@change-vector":"A:1"}}],"Includes":{}}"#),
                false,
            )
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.results.len(), 1);
        assert_eq!(result.results[0]["Name"], "John");
        assert!(result.includes.is_empty());

        let mut command = GetDocumentsCommand::new("users/2");
        command.set_response(None, false).unwrap();
        assert_eq!(command.into_result(), None);
    }

    #[test]
    fn ignores_the_next_page_start_older_servers_send() {
        // GetDocumentsResult.NextPageStart is gone in 7.2.
        let mut command = GetDocumentsCommand::new("users/1");
        command
            .set_response(
                Some(br#"{"Results":[],"Includes":{},"NextPageStart":5}"#),
                false,
            )
            .unwrap();
        let result = command.into_result().unwrap();
        assert!(result.results.is_empty());
    }
}
