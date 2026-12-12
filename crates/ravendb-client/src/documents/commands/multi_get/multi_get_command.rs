//! Port of `Raven.Client/Documents/Commands/MultiGet/MultiGetCommand.cs`.

use super::{GetRequest, GetResponse};
use crate::constants::headers;
use crate::documents::session::SessionInfo;
use crate::exceptions::{Error, Result};
use crate::http::raven_command::take_result;
use crate::http::{
    AggressiveCacheMode, AggressiveCacheOptions, HttpCache, RavenCommand, RavenRequest,
    RavenResponse, ReleaseCacheItem, RequestBody, RequestExecutor, ResponseDisposeHandling,
    ResponseType, ServerNode,
};
use bytes::Bytes;
use http::StatusCode;
use serde::ser::SerializeMap;
use serde::{Deserialize, Serialize, Serializer};
use serde_json::value::RawValue;
use serde_json::{Map, Value};
use std::fmt;

/// Port of `MultiGetCommand`: sends several GET requests in one `POST /multi_get` and
/// returns one [`GetResponse`] per request, in order.
///
/// Each request is answered from the executor's HTTP cache when possible: the command sends
/// the cached change vector (`If-None-Match`) and replays the cached body on `304`. When
/// aggressive caching is on (see
/// [`DocumentStore::aggressively_cache_for`](crate::DocumentStore::aggressively_cache_for))
/// and every request is fresh in the cache, no request is sent at all
/// ([`aggressively_cached`](Self::aggressively_cached)).
///
/// ```no_run
/// use ravendb_client::documents::commands::multi_get::{GetRequest, MultiGetCommand};
/// use ravendb_client::RavenCommand;
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// let executor = store.request_executor(None)?;
/// let mut command = MultiGetCommand::new(
///     &executor,
///     vec![
///         GetRequest::new("/docs").query("?&id=users%2F1"),
///         GetRequest::new("/docs").query("?&id=users%2F2"),
///     ],
/// );
/// executor.execute(&mut command, None).await?;
/// for response in command.into_result() {
///     println!("{} {:?}", response.status_code, response.result);
/// }
/// # Ok(()) }
/// ```
pub struct MultiGetCommand {
    commands: Vec<GetRequest>,
    no_caching: bool,
    aggressive_caching: Option<AggressiveCacheOptions>,
    base_url: String,
    /// Port of `_cached`: the cache entries behind the `If-None-Match` headers of this attempt.
    cached: Option<Vec<Option<ReleaseCacheItem>>>,
    result: Option<Vec<GetResponse>>,
    aggressively_cached: bool,
}

impl fmt::Debug for MultiGetCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MultiGetCommand")
            .field("commands", &self.commands)
            .field("aggressively_cached", &self.aggressively_cached)
            .finish_non_exhaustive()
    }
}

impl MultiGetCommand {
    /// Port of `MultiGetCommand(requestExecutor, commands)`: the aggressive-caching options
    /// in effect for the caller (see [`RequestExecutor::aggressive_caching`]) are taken now.
    pub fn new(executor: &RequestExecutor, commands: Vec<GetRequest>) -> Self {
        Self::with_session_info(executor, commands, None)
    }

    /// Port of the internal constructor taking the session's `SessionInfo`: a session with
    /// `no_caching` neither reads nor revalidates cached responses.
    pub(crate) fn with_session_info(
        executor: &RequestExecutor,
        commands: Vec<GetRequest>,
        session_info: Option<&SessionInfo>,
    ) -> Self {
        Self {
            commands,
            no_caching: session_info.is_some_and(SessionInfo::no_caching),
            aggressive_caching: executor.aggressive_caching(),
            base_url: String::new(),
            cached: None,
            result: None,
            aggressively_cached: false,
        }
    }

    /// Port of the internal `AggressivelyCached`: every response came from the cache, without
    /// a request.
    pub fn aggressively_cached(&self) -> bool {
        self.aggressively_cached
    }

    /// The requests, with the `If-None-Match` headers of the last attempt.
    pub fn requests(&self) -> &[GetRequest] {
        &self.commands
    }

    /// Port of `GetCacheKey`.
    fn cache_key(&self, command: &GetRequest) -> String {
        let request_url = format!("{}{}", self.base_url, command.url_and_query());
        match &command.method {
            Some(method) => format!("{method}-{request_url}"),
            None => request_url,
        }
    }

    /// Port of `DisposeCache`: a retry on another node can't use the change vectors of the
    /// previous node's responses.
    fn dispose_cache(&mut self) {
        if self.cached.take().is_some() {
            for command in &mut self.commands {
                command.remove_header(headers::IF_NONE_MATCH);
            }
        }
    }

    /// Port of `MaybeReadAllFromCache`.
    fn maybe_read_all_from_cache(&mut self, cache: &HttpCache) -> bool {
        self.dispose_cache();
        let options = self.aggressive_caching;
        let mut read_all_from_cache = options.is_some();
        let track_changes = options.is_some_and(|o| o.mode == AggressiveCacheMode::TrackChanges);
        let count = self.commands.len();
        for index in 0..count {
            if self.commands[index]
                .header_value(headers::IF_NONE_MATCH)
                .is_some()
            {
                // The command handles this header itself; leave it alone. C# keeps reading
                // the others from the cache and answers this one with an empty 304; here
                // the request goes to the server, so a conditional load is never answered
                // without it.
                read_all_from_cache = false;
                continue;
            }
            let key = self.cache_key(&self.commands[index]);
            let cached_item = cache.get(&key);
            let Some(change_vector) = cached_item.change_vector().map(str::to_owned) else {
                read_all_from_cache = false;
                continue;
            };
            if let Some(options) = options
                && read_all_from_cache
                && ((track_changes && cached_item.might_have_been_modified())
                    || cached_item.age() > options.duration
                    || !self.commands[index].can_cache_aggressively)
            {
                read_all_from_cache = false;
            }
            self.commands[index].set_header(
                headers::IF_NONE_MATCH.to_owned(),
                format!("\"{change_vector}\""),
            );
            let cached = self
                .cached
                .get_or_insert_with(|| (0..count).map(|_| None).collect());
            cached[index] = Some(cached_item);
        }
        if read_all_from_cache {
            let cached = self.cached.take().unwrap_or_default();
            let responses = (0..count)
                .map(|index| {
                    GetResponse::new(
                        StatusCode::NOT_MODIFIED,
                        cached
                            .get(index)
                            .and_then(Option::as_ref)
                            .and_then(ReleaseCacheItem::payload)
                            .and_then(raw_from_bytes),
                    )
                })
                .collect();
            self.result = Some(responses);
        }
        read_all_from_cache
    }

    /// Port of `MaybeSetCache`.
    fn maybe_set_cache(&self, cache: &HttpCache, response: &GetResponse, index: usize) {
        if response.status_code == StatusCode::NOT_MODIFIED {
            // Not modified: the cached item is fresh again.
            if let Some(item) = self.cached_item(index) {
                item.not_modified();
            }
            return;
        }
        let key = self.cache_key(&self.commands[index]);
        let Some(result) = &response.result else {
            cache.set_not_found(&key, self.aggressively_cached);
            return;
        };
        let Some(change_vector) = response.etag_header() else {
            return;
        };
        cache.set(
            &key,
            &change_vector,
            Bytes::copy_from_slice(result.get().as_bytes()),
        );
    }

    fn cached_item(&self, index: usize) -> Option<&ReleaseCacheItem> {
        self.cached.as_ref()?.get(index)?.as_ref()
    }

    /// Port of `SetResponseRaw`: reads `{"Results": [...]}`.
    fn read_responses(&mut self, cache: &HttpCache, body: &[u8]) -> Result<()> {
        let wire: WireResults = serde_json::from_slice(body)
            .map_err(|e| Error::deserialization("multi_get/response", e))?;
        let mut results = Vec::with_capacity(self.commands.len());
        for (index, wire) in wire.results.into_iter().enumerate() {
            if index >= self.commands.len() {
                break;
            }
            let status_code = StatusCode::from_u16(wire.status_code).map_err(|_| {
                Error::invalid_operation(format!(
                    "Invalid status code {} in a multi-get response",
                    wire.status_code
                ))
            })?;
            let headers = wire
                .headers
                .unwrap_or_default()
                .into_iter()
                .map(|(name, value)| {
                    let value = match value {
                        Value::String(text) => text,
                        other => other.to_string(),
                    };
                    (name, value)
                })
                .collect();
            let response = GetResponse {
                result: wire.result,
                headers,
                status_code,
                ..GetResponse::default()
            };
            self.maybe_set_cache(cache, &response, index);
            let response = match self.cached_item(index) {
                Some(item) if status_code == StatusCode::NOT_MODIFIED => GetResponse::new(
                    StatusCode::NOT_MODIFIED,
                    item.payload().and_then(raw_from_bytes),
                ),
                _ => response,
            };
            results.push(response);
        }
        self.cached = None;
        self.result = Some(results);
        Ok(())
    }
}

fn raw_from_bytes(bytes: &Bytes) -> Option<Box<RawValue>> {
    let text = String::from_utf8(bytes.to_vec()).ok()?;
    RawValue::from_string(text).ok()
}

/// The request body: `{"Requests": [{"Url", "Query", "Method", "Headers", "Content"}]}`, in
/// C#'s property order.
#[derive(Serialize)]
struct WireBody<'a> {
    #[serde(rename = "Requests")]
    requests: Vec<WireRequest<'a>>,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct WireRequest<'a> {
    url: String,
    query: Option<&'a str>,
    method: Option<&'a str>,
    headers: WireHeaders<'a>,
    content: Option<&'a RawValue>,
}

struct WireHeaders<'a>(&'a [(String, String)]);

impl Serialize for WireHeaders<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.0.len()))?;
        for (name, value) in self.0 {
            map.serialize_entry(name, value)?;
        }
        map.end()
    }
}

#[derive(Deserialize)]
struct WireResults {
    #[serde(rename = "Results")]
    results: Vec<WireResponse>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WireResponse {
    #[serde(default)]
    result: Option<Box<RawValue>>,
    #[serde(default)]
    headers: Option<Map<String, Value>>,
    #[serde(default)]
    status_code: u16,
}

impl RavenCommand for MultiGetCommand {
    type Result = Vec<GetResponse>;

    fn is_read_request(&self) -> bool {
        false
    }

    fn response_type(&self) -> ResponseType {
        ResponseType::Raw
    }

    /// Port of the part of `CreateRequest` that returns `null`: every response is fresh in
    /// the cache while aggressive caching is on.
    fn try_complete_without_request(
        &mut self,
        node: &ServerNode,
        cache: &HttpCache,
    ) -> Result<bool> {
        self.base_url = format!("{}/databases/{}", node.url, node.database);
        self.aggressively_cached = false;
        if !self.no_caching && self.maybe_read_all_from_cache(cache) {
            self.aggressively_cached = true;
            return Ok(true);
        }
        Ok(false)
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        let url = format!("{}/databases/{}/multi_get", node.url, node.database);
        let body = WireBody {
            requests: self
                .commands
                .iter()
                .map(|command| WireRequest {
                    url: format!("/databases/{}{}", node.database, command.url),
                    query: command.query.as_deref(),
                    method: command.method.as_ref().map(http::Method::as_str),
                    headers: WireHeaders(&command.headers),
                    content: command.content.as_deref(),
                })
                .collect(),
        };
        Ok(RavenRequest::post(url).with_body(RequestBody::json(&body)?))
    }

    async fn process_response(
        &mut self,
        cache: &HttpCache,
        response: RavenResponse,
        _url: &str,
    ) -> Result<ResponseDisposeHandling> {
        let body = response.bytes().await?;
        self.read_responses(cache, &body)?;
        Ok(ResponseDisposeHandling::Automatic)
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        match response {
            Some(response) => {
                let body = response.bytes().await?;
                self.read_responses(&HttpCache::new(0), &body)
            }
            None => Err(Error::invalid_response()),
        }
    }

    fn into_result(self) -> Vec<GetResponse> {
        take_result(self.result, "MultiGetCommand")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::http::RavenResponse;
    use http::HeaderMap;
    use std::time::Duration;

    fn executor() -> std::sync::Arc<RequestExecutor> {
        let store = crate::DocumentStore::builder()
            .urls(["http://127.0.0.1:8080"])
            .database("db")
            .initialize()
            .expect("store");
        store.request_executor(None).expect("executor")
    }

    fn node() -> ServerNode {
        ServerNode::new("http://127.0.0.1:8080", "db")
    }

    #[test]
    fn writes_the_requests_as_csharp_does() {
        let executor = executor();
        let command = MultiGetCommand::new(
            &executor,
            vec![
                GetRequest::new("/docs").query("?&id=users%2F1"),
                GetRequest::new("/queries")
                    .method(http::Method::POST)
                    .header("If-None-Match", "\"A:1\"")
                    .content(
                        RawValue::from_string(r#"{"Query":"from Users"}"#.to_owned()).unwrap(),
                    ),
            ],
        );
        let request = command.create_request(&node()).expect("request");
        assert_eq!(request.method, http::Method::POST);
        assert_eq!(request.url, "http://127.0.0.1:8080/databases/db/multi_get");
        let body = std::str::from_utf8(request.body.as_ref().unwrap().as_bytes())
            .unwrap()
            .to_owned();
        assert_eq!(
            body,
            r#"{"Requests":[{"Url":"/databases/db/docs","Query":"?&id=users%2F1","Method":null,"Headers":{},"Content":null},{"Url":"/databases/db/queries","Query":null,"Method":"POST","Headers":{"If-None-Match":"\"A:1\""},"Content":{"Query":"from Users"}}]}"#
        );
    }

    fn raw_response(body: &'static str) -> RavenResponse {
        RavenResponse::from_bytes(
            "http://127.0.0.1:8080/databases/db/multi_get".to_owned(),
            StatusCode::OK,
            HeaderMap::new(),
            Bytes::from_static(body.as_bytes()),
        )
    }

    #[tokio::test]
    async fn caches_responses_and_replays_them_on_304() {
        let executor = executor();
        let cache = HttpCache::new(1024 * 1024);
        let requests = vec![
            GetRequest::new("/docs").query("?&id=users%2F1"),
            GetRequest::new("/docs").query("?&id=users%2F2"),
        ];
        let mut first = MultiGetCommand::new(&executor, requests.clone());
        assert!(!first.try_complete_without_request(&node(), &cache).unwrap());
        first
            .process_response(
                &cache,
                raw_response(
                    r#"{"Results":[{"Result":{"Results":[{"Name":"A"}]},"Headers":{"ETag":"\"A:1-x\""},"StatusCode":200},{"Result":null,"Headers":{},"StatusCode":404}]}"#,
                ),
                "",
            )
            .await
            .unwrap();
        let responses = first.into_result();
        assert_eq!(responses.len(), 2);
        assert_eq!(responses[1].status_code, StatusCode::NOT_FOUND);
        let key = "http://127.0.0.1:8080/databases/db/docs?&id=users%2F1";
        assert_eq!(cache.get(key).change_vector(), Some("A:1-x"));
        assert!(
            cache
                .get("http://127.0.0.1:8080/databases/db/docs?&id=users%2F2")
                .item()
                .unwrap()
                .flags()
                .not_found
        );

        // The next command revalidates with the cached change vectors.
        let mut second = MultiGetCommand::new(&executor, requests);
        assert!(
            !second
                .try_complete_without_request(&node(), &cache)
                .unwrap()
        );
        assert_eq!(
            second.requests()[0].header_value("If-None-Match"),
            Some("\"A:1-x\"")
        );
        second
            .process_response(
                &cache,
                raw_response(
                    r#"{"Results":[{"Result":null,"Headers":{},"StatusCode":304},{"Result":null,"Headers":{},"StatusCode":304}]}"#,
                ),
                "",
            )
            .await
            .unwrap();
        let responses = second.into_result();
        assert_eq!(responses[0].status_code, StatusCode::NOT_MODIFIED);
        let replayed: Value = responses[0].result_as().unwrap().unwrap();
        assert_eq!(replayed["Results"][0]["Name"], "A");
    }

    #[test]
    fn aggressively_cached_requests_send_nothing() {
        let executor = executor();
        let cache = HttpCache::new(1024 * 1024);
        let key = "http://127.0.0.1:8080/databases/db/docs?&id=users%2F1";
        cache.set(key, "A:1-x", Bytes::from_static(br#"{"Results":[]}"#));
        let requests = vec![GetRequest::new("/docs").query("?&id=users%2F1")];

        let mut command = MultiGetCommand::new(&executor, requests.clone());
        command.aggressive_caching = Some(AggressiveCacheOptions::new(
            Duration::from_secs(60),
            AggressiveCacheMode::DoNotTrackChanges,
        ));
        assert!(
            command
                .try_complete_without_request(&node(), &cache)
                .unwrap()
        );
        assert!(command.aggressively_cached());
        let responses = command.into_result();
        assert_eq!(responses[0].status_code, StatusCode::NOT_MODIFIED);
        assert!(responses[0].result.is_some());

        // A request that can't be cached aggressively goes to the server.
        let mut command = MultiGetCommand::new(
            &executor,
            vec![requests[0].clone().can_cache_aggressively(false)],
        );
        command.aggressive_caching = Some(AggressiveCacheOptions::new(
            Duration::from_secs(60),
            AggressiveCacheMode::DoNotTrackChanges,
        ));
        assert!(
            !command
                .try_complete_without_request(&node(), &cache)
                .unwrap()
        );

        // Sessions with no_caching never read the cache.
        let info = SessionInfo::new();
        info.set_no_caching(true);
        let mut command = MultiGetCommand::with_session_info(&executor, requests, Some(&info));
        command.aggressive_caching = Some(AggressiveCacheOptions::new(
            Duration::from_secs(60),
            AggressiveCacheMode::DoNotTrackChanges,
        ));
        assert!(
            !command
                .try_complete_without_request(&node(), &cache)
                .unwrap()
        );
        assert!(
            command.requests()[0]
                .header_value("If-None-Match")
                .is_none()
        );
    }
}
