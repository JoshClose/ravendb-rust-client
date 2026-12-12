//! Port of `Raven.Client/Http/RavenCommand.cs`, `RavenCommandResponseType` and
//! `ResponseDisposeHandling`, plus `IBroadcast` and `IRaftCommand` as trait methods.

use crate::exceptions::{Error, Result};
use crate::http::{HttpCache, RavenRequest, RavenResponse, ServerNode};
use http::StatusCode;
use std::future::Future;
use std::time::Duration;

/// Port of `RavenCommandResponseType`: how a command's response body is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResponseType {
    /// No body is read.
    Empty,
    /// A JSON body, passed to [`RavenCommand::set_response`] (and cached).
    Object,
    /// The body is passed as a stream to [`RavenCommand::set_response_raw`].
    Raw,
}

/// Port of `ResponseDisposeHandling`, returned by [`RavenCommand::process_response`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum ResponseDisposeHandling {
    /// The command kept the response (C# leaves disposing it to the command).
    Manually,
    /// The executor is done with the response.
    Automatic,
}

/// A request to a RavenDB node and the handling of its response (C#'s `RavenCommand<T>`).
///
/// Run commands through [`RequestExecutor::execute`](crate::http::RequestExecutor::execute)
/// and take the result with [`into_result`](Self::into_result):
///
/// ```no_run
/// # async fn demo(store: ravendb_client::DocumentStore) -> ravendb_client::Result<()> {
/// use ravendb_client::documents::commands::GetDocumentsCommand;
/// use ravendb_client::prelude::*;
///
/// let executor = store.request_executor(None)?;
/// let mut command = GetDocumentsCommand::new("users/1");
/// executor.execute(&mut command, None).await?;
/// let result = command.into_result(); // None if users/1 doesn't exist
/// # Ok(()) }
/// ```
///
/// What C# keeps on the command for the executor's own use (`FailedNodes`, `StatusCode`,
/// `NumberOfAttempts`, `FailoverTopologyEtag`) lives in the executor's per-execution state.
pub trait RavenCommand: Send {
    /// What [`into_result`](Self::into_result) returns.
    type Result: Send;

    /// Port of `IsReadRequest`: reads can go to any node and be cached.
    fn is_read_request(&self) -> bool;

    /// Port of `ResponseType`.
    fn response_type(&self) -> ResponseType {
        ResponseType::Object
    }

    /// Port of `CreateRequest`: builds the request for `node`. The URL is absolute and built
    /// as C# builds it; it is also the HTTP cache key.
    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest>;

    /// Port of a `CreateRequest` that returns `null` (as `MultiGetCommand`'s does when every
    /// response is aggressively cached): called before each attempt on `node`, ahead of
    /// [`create_request`](Self::create_request). Returning `true` means the command already
    /// has its result and no request is sent. The default returns `false`.
    fn try_complete_without_request(
        &mut self,
        node: &ServerNode,
        cache: &HttpCache,
    ) -> Result<bool> {
        let _ = (node, cache);
        Ok(false)
    }

    /// Port of `SetResponse`, for [`ResponseType::Object`] commands. `response` is `None` for
    /// a 404 and for an empty body. `from_cache` is true when the body was replayed from the
    /// HTTP cache.
    ///
    /// Unlike C#, the default [`process_response`](Self::process_response) also calls this
    /// with `None` for `204 No Content` and for empty bodies (C# skips `SetResponse`), so a
    /// command whose result must be present can fail with [`Error::InvalidData`] (C#'s
    /// `ThrowInvalidResponse`) instead of leaving no result.
    ///
    /// The default fails like C#'s: "Response is invalid." for `Empty` and `Raw` commands,
    /// and an [`Error::InvalidOperation`] asking `Object` commands to override it.
    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        let _ = (response, from_cache);
        match self.response_type() {
            ResponseType::Empty | ResponseType::Raw => Err(Error::invalid_response()),
            response_type => Err(Error::invalid_operation(format!(
                "'{}' command must override the set_response method which expects response with the following type: {response_type:?}.",
                std::any::type_name::<Self>()
            ))),
        }
    }

    /// Port of `SetResponseRaw`, for [`ResponseType::Raw`] commands. `response` is `None`
    /// for a 404. The default returns [`Error::NotSupported`].
    fn set_response_raw(
        &mut self,
        response: Option<RavenResponse>,
    ) -> impl Future<Output = Result<()>> + Send {
        drop(response);
        async {
            Err(Error::not_supported(
                "When response_type is set to Raw then please override this method to handle the response.",
            ))
        }
    }

    /// Port of `ProcessResponse`, called for successful responses (2xx).
    ///
    /// The default does nothing for [`ResponseType::Empty`]; for [`ResponseType::Object`] it
    /// reads the body, stores it in `cache` under `url` if [`can_cache`](Self::can_cache) and
    /// the response has an `ETag`, and calls [`set_response`](Self::set_response); for
    /// [`ResponseType::Raw`] it calls [`set_response_raw`](Self::set_response_raw). HEAD and
    /// conditional commands override it to inspect the status and headers.
    fn process_response(
        &mut self,
        cache: &HttpCache,
        response: RavenResponse,
        url: &str,
    ) -> impl Future<Output = Result<ResponseDisposeHandling>> + Send {
        async move {
            match self.response_type() {
                ResponseType::Empty => Ok(ResponseDisposeHandling::Automatic),
                ResponseType::Raw => {
                    if response.status() == StatusCode::NO_CONTENT {
                        return Ok(ResponseDisposeHandling::Automatic);
                    }
                    self.set_response_raw(Some(response)).await?;
                    Ok(ResponseDisposeHandling::Automatic)
                }
                _ => {
                    if response.status() == StatusCode::NO_CONTENT {
                        self.set_response(None, false)?;
                        return Ok(ResponseDisposeHandling::Automatic);
                    }
                    let change_vector = response.etag_header();
                    let body = response.bytes().await?;
                    if body.is_empty() {
                        self.set_response(None, false)?;
                        return Ok(ResponseDisposeHandling::Automatic);
                    }
                    // Port of CacheResponse.
                    if self.can_cache()
                        && let Some(change_vector) = change_vector
                    {
                        cache.set(url, &change_vector, body.clone());
                    }
                    self.set_response(Some(&body), false)?;
                    Ok(ResponseDisposeHandling::Automatic)
                }
            }
        }
    }

    /// Takes the result after a successful execution.
    fn into_result(self) -> Self::Result
    where
        Self: Sized;

    /// Port of `Timeout`: the request timeout, overriding the conventions' `request_timeout`.
    fn timeout(&self) -> Option<Duration> {
        None
    }

    /// Port of `CanCache`: whether responses are stored in the HTTP cache.
    fn can_cache(&self) -> bool {
        true
    }

    /// Port of `CanCacheAggressively`.
    fn can_cache_aggressively(&self) -> bool {
        true
    }

    /// Port of `CanReadFromCache`.
    fn can_read_from_cache(&self) -> bool {
        true
    }

    /// Port of `SelectedNodeTag`: run on this node only (no failover).
    fn selected_node_tag(&self) -> Option<&str> {
        None
    }

    /// Port of `IRaftCommand.RaftUniqueRequestId`: commands that change the cluster state
    /// return an id (from [`RaftIdGenerator`](crate::util::RaftIdGenerator)), sent as
    /// `raft-request-id`.
    fn raft_unique_request_id(&self) -> Option<&str> {
        None
    }

    /// Port of `OnResponseFailure`, called before the error of an unsuccessful response is
    /// read. Returning an error replaces the server's (C#'s override throws), as
    /// `GetAttachmentOperation` does for `416 Range Not Satisfiable`.
    fn on_response_failure(&mut self, response_status: StatusCode) -> Result<()> {
        let _ = response_status;
        Ok(())
    }

    /// Port of `IBroadcast.PrepareToBroadcast`: commands that may run on all nodes when the
    /// chosen node is down return a fresh copy of themselves for each node. The first copy
    /// that succeeds replaces the command. `None` (the default) means the command isn't
    /// broadcast.
    fn prepare_to_broadcast(&self) -> Option<Self>
    where
        Self: Sized,
    {
        None
    }
}

/// For commands whose result must be present: returns the stored result, panicking with a
/// clear message if the command was not executed successfully first.
pub(crate) fn take_result<T>(result: Option<T>, command: &str) -> T {
    match result {
        Some(result) => result,
        None => {
            panic!("{command}::into_result was called before the command was executed successfully")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use http::HeaderMap;

    #[derive(Default)]
    struct Echo {
        result: Option<Option<String>>,
        from_cache: bool,
    }

    impl RavenCommand for Echo {
        type Result = Option<String>;

        fn is_read_request(&self) -> bool {
            true
        }

        fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
            Ok(RavenRequest::get(format!("{}/echo", node.url)))
        }

        fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
            self.from_cache = from_cache;
            self.result = Some(response.map(|r| String::from_utf8_lossy(r).into_owned()));
            Ok(())
        }

        fn into_result(self) -> Self::Result {
            take_result(self.result, "Echo")
        }
    }

    struct Empty;

    impl RavenCommand for Empty {
        type Result = ();

        fn is_read_request(&self) -> bool {
            false
        }

        fn response_type(&self) -> ResponseType {
            ResponseType::Empty
        }

        fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
            Ok(RavenRequest::delete(format!("{}/x", node.url)))
        }

        fn into_result(self) {}
    }

    fn response(status: StatusCode, etag: Option<&str>, body: &'static str) -> RavenResponse {
        let mut headers = HeaderMap::new();
        if let Some(etag) = etag {
            headers.insert("ETag", etag.parse().unwrap());
        }
        RavenResponse::from_bytes("http://a/echo", status, headers, body)
    }

    #[tokio::test]
    async fn object_responses_are_cached_and_set() {
        let cache = HttpCache::new(1024);
        let mut command = Echo::default();
        let handling = command
            .process_response(
                &cache,
                response(StatusCode::OK, Some("\"A:1\""), "{\"a\":1}"),
                "http://a/echo",
            )
            .await
            .unwrap();
        assert_eq!(handling, ResponseDisposeHandling::Automatic);
        assert!(!command.from_cache);
        assert_eq!(command.into_result().as_deref(), Some("{\"a\":1}"));
        assert_eq!(cache.get("http://a/echo").change_vector(), Some("A:1"));
    }

    #[tokio::test]
    async fn no_content_and_empty_bodies_set_none() {
        let cache = HttpCache::new(1024);
        for r in [
            response(StatusCode::NO_CONTENT, None, ""),
            response(StatusCode::OK, Some("\"A:1\""), ""),
        ] {
            let mut command = Echo::default();
            command.process_response(&cache, r, "u").await.unwrap();
            assert_eq!(command.into_result(), None);
        }
        assert_eq!(cache.number_of_items(), 0);
    }

    #[tokio::test]
    async fn defaults_fail_like_csharp() {
        let mut command = Empty;
        assert!(matches!(
            command.set_response(None, false),
            Err(Error::InvalidData { message, .. }) if message == "Response is invalid."
        ));
        assert!(matches!(
            command.set_response_raw(None).await,
            Err(Error::NotSupported { .. })
        ));
        let cache = HttpCache::new(1024);
        command
            .process_response(&cache, response(StatusCode::OK, None, "ignored"), "u")
            .await
            .unwrap();
        assert!(command.prepare_to_broadcast().is_none());
        assert_eq!(command.timeout(), None);
    }

    #[test]
    #[should_panic(expected = "Echo::into_result was called before")]
    fn into_result_before_execution_panics() {
        let _ = Echo::default().into_result();
    }
}
