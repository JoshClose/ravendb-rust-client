//! Port of `Raven.Client/Documents/Commands/QueryCommand.cs` (with `AbstractQueryCommand`).

use crate::documents::queries::{IndexQuery, QueryResult};
use crate::exceptions::{Error, Result};
use crate::http::{RavenCommand, RavenRequest, RequestBody, ServerNode};
use crate::util::escape_data_string;
use std::time::Duration;

/// Port of `AbstractQueryCommand.AdditionalTimeToAddToTimeout`.
const ADDITIONAL_TIME_TO_ADD_TO_TIMEOUT: Duration = Duration::from_secs(10);

/// Port of `QueryCommand`: `POST /databases/{db}/queries?queryHash=…`, running an
/// [`IndexQuery`].
///
/// The result is `None` when the server answered 404 (the index doesn't exist). The session's
/// query builder sends this command; use it directly to get the raw [`QueryResult`]:
///
/// ```no_run
/// # async fn demo(store: &ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::commands::QueryCommand;
/// use ravendb_client::documents::queries::IndexQuery;
/// use ravendb_client::http::RavenCommand;
///
/// let executor = store.request_executor(None)?;
/// let query = IndexQuery::new("from Users where Name = $name").with_parameter("name", "John")?;
/// let mut command = QueryCommand::new(query, store.conventions().global_http_client_timeout())?;
/// executor.execute(&mut command, None).await?;
/// let result = command.into_result();
/// # Ok(()) }
/// ```
#[derive(Debug, Clone)]
pub struct QueryCommand {
    index_query: IndexQuery,
    body: RequestBody,
    query_hash: u64,
    metadata_only: bool,
    index_entries_only: bool,
    timeout: Option<Duration>,
    can_cache: bool,
    can_cache_aggressively: bool,
    result: Option<QueryResult>,
}

impl QueryCommand {
    /// Port of `QueryCommand(session, indexQuery)`. `global_http_client_timeout` is the
    /// conventions' (C# reads it from the session's request executor); a wait-for-non-stale
    /// timeout gets 10 more seconds within it, for the server to send the response.
    pub fn new(index_query: IndexQuery, global_http_client_timeout: Duration) -> Result<Self> {
        let body = RequestBody::json(&index_query)?;
        let timeout = index_query
            .wait_for_non_stale_results_timeout
            .map(|timeout| {
                if timeout < global_http_client_timeout {
                    if global_http_client_timeout - timeout > ADDITIONAL_TIME_TO_ADD_TO_TIMEOUT {
                        timeout + ADDITIONAL_TIME_TO_ADD_TO_TIMEOUT
                    } else {
                        global_http_client_timeout
                    }
                } else {
                    timeout
                }
            });
        let can_cache = !index_query.disable_caching;
        let can_cache_aggressively = can_cache && !index_query.wait_for_non_stale_results;
        Ok(Self {
            query_hash: index_query.query_hash(),
            index_query,
            body,
            metadata_only: false,
            index_entries_only: false,
            timeout,
            can_cache,
            can_cache_aggressively,
            result: None,
        })
    }

    /// Port of the `metadataOnly` argument: return only the documents' metadata.
    #[must_use]
    pub fn metadata_only(mut self, metadata_only: bool) -> Self {
        self.metadata_only = metadata_only;
        self
    }

    /// Port of the `indexEntriesOnly` argument: return the index entries
    /// (`debug=entries`) instead of the documents.
    #[must_use]
    pub fn index_entries_only(mut self, index_entries_only: bool) -> Self {
        self.index_entries_only = index_entries_only;
        self
    }

    /// The query this command sends.
    pub fn index_query(&self) -> &IndexQuery {
        &self.index_query
    }
}

/// Appends the query's `tag` (RavenDB 7.2) as the `tag` query-string parameter, unless it is
/// blank.
pub(crate) fn append_tag(url: &mut String, index_query: &IndexQuery) {
    if let Some(tag) = index_query.tag.as_deref()
        && !tag.trim().is_empty()
    {
        url.push_str("&tag=");
        url.push_str(&escape_data_string(tag));
    }
}

impl RavenCommand for QueryCommand {
    type Result = Option<QueryResult>;

    fn is_read_request(&self) -> bool {
        true
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        // The query hash makes the URL unique per query, for the HTTP cache of these POSTs.
        let mut url = format!(
            "{}/databases/{}/queries?queryHash={}",
            node.url, node.database, self.query_hash
        );
        if self.metadata_only {
            url.push_str("&metadataOnly=true");
        }
        if self.index_entries_only {
            url.push_str("&debug=entries");
        }
        append_tag(&mut url, &self.index_query);
        Ok(RavenRequest::post(url).with_body(self.body.clone()))
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        let Some(response) = response else {
            self.result = None;
            return Ok(());
        };
        let mut result: QueryResult = serde_json::from_slice(response)
            .map_err(|e| Error::deserialization("the query result", e))?;
        if from_cache {
            result.duration_in_ms = -1;
            result.timings = None;
        }
        self.result = Some(result);
        Ok(())
    }

    fn into_result(self) -> Option<QueryResult> {
        self.result
    }

    fn timeout(&self) -> Option<Duration> {
        self.timeout
    }

    fn can_cache(&self) -> bool {
        self.can_cache
    }

    fn can_cache_aggressively(&self) -> bool {
        self.can_cache_aggressively
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node() -> ServerNode {
        ServerNode::new("http://localhost:8080", "db")
    }

    #[test]
    fn builds_the_request_like_csharp() {
        let query = IndexQuery::new("from 'Users'");
        let hash = query.query_hash();
        let command = QueryCommand::new(query, Duration::from_secs(43_200))
            .unwrap()
            .metadata_only(true);
        let request = command.create_request(&node()).unwrap();
        assert_eq!(
            request.url,
            format!(
                "http://localhost:8080/databases/db/queries?queryHash={hash}&metadataOnly=true"
            )
        );
        assert!(command.can_cache());
        assert_eq!(command.timeout(), None);
    }

    #[test]
    fn sends_the_tag_like_csharp() {
        let mut query = IndexQuery::new("from 'Users'");
        query.tag = Some("reports/a b&c=d".to_owned());
        let hash = query.query_hash();
        let command = QueryCommand::new(query.clone(), Duration::from_secs(1)).unwrap();
        assert_eq!(
            command.create_request(&node()).unwrap().url,
            format!(
                "http://localhost:8080/databases/db/queries?queryHash={hash}&tag=reports%2Fa%20b%26c%3Dd"
            )
        );
        // The tag isn't part of the hash or the body, and a blank tag isn't sent.
        query.tag = Some(" ".to_owned());
        assert_eq!(query.query_hash(), hash);
        let command = QueryCommand::new(query, Duration::from_secs(1)).unwrap();
        assert_eq!(
            command.create_request(&node()).unwrap().url,
            format!("http://localhost:8080/databases/db/queries?queryHash={hash}")
        );
    }

    #[test]
    fn adds_time_to_the_wait_timeout() {
        let query = IndexQuery::new("from 'Users'")
            .wait_for_non_stale_results(Some(Duration::from_secs(15)));
        let command = QueryCommand::new(query.clone(), Duration::from_secs(43_200)).unwrap();
        assert_eq!(command.timeout(), Some(Duration::from_secs(25)));
        assert!(!command.can_cache_aggressively());
        let command = QueryCommand::new(query.clone(), Duration::from_secs(20)).unwrap();
        assert_eq!(command.timeout(), Some(Duration::from_secs(20)));
        let command = QueryCommand::new(query, Duration::from_secs(10)).unwrap();
        assert_eq!(command.timeout(), Some(Duration::from_secs(15)));
    }

    #[test]
    fn reads_cached_results_without_duration() {
        let mut command =
            QueryCommand::new(IndexQuery::new("from 'Users'"), Duration::MAX).unwrap();
        command
            .set_response(
                Some(br#"{"Results":[],"DurationInMs":5,"Timings":{"DurationInMs":5}}"#),
                true,
            )
            .unwrap();
        let result = command.into_result().unwrap();
        assert_eq!(result.duration_in_ms, -1);
        assert!(result.timings.is_none());
    }
}
