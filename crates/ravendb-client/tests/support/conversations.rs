//! Sending operations with `store.maintenance()` while keeping their wire traffic, for
//! assertions on what went over the wire and for fixture recordings.
//!
//! - [`Traffic`] keeps every request the store's request executor sends, as it sends it
//!   (C#'s `OnBeforeRequest`): the URL with the `raft-request-id` the executor adds, the
//!   command's headers, and the body before compression. A streamed body (a multipart turn
//!   with attachment commands) is only read while it is sent, so it isn't kept: see
//!   [`wire`](super::wire) for those.
//! - [`Traffic::send`] sends an operation with `store.maintenance()`. While fixtures are being
//!   recorded ([`recording`]), it wraps the operation in a [`Teed`] one, which keeps the
//!   response body as received before the operation's own command reads it. The client's
//!   commands parse what they read, so only that wrapper can give a recorder the server's
//!   bytes; otherwise the operation is sent as it is.

#![allow(dead_code)] // each test binary uses a different part of the support module

use super::fixtures::{multipart_boundary, recording};
use bytes::Bytes;
use ravendb_client::documents::DocumentStore;
use ravendb_client::documents::conventions::DocumentConventions;
use ravendb_client::documents::operations::MaintenanceOperation;
use ravendb_client::http::{
    HttpCache, RavenCommand, RavenRequest, RavenResponse, ResponseDisposeHandling, ResponseType,
    ServerNode,
};
use ravendb_client::{Error, Result};
use serde_json::Value;
use std::sync::{Arc, Mutex, PoisonError};

/// A request as the request executor sent it.
#[derive(Debug, Clone)]
pub struct CapturedRequest {
    /// `GET`, `POST`, ….
    pub method: String,
    /// The path and query string, from `/databases/`, with the database written as
    /// `{database}`.
    pub path: String,
    /// The `Content-Type` the command set (multipart requests set one).
    pub content_type: Option<String>,
    /// The body, uncompressed (empty for none, and for a streamed body).
    pub body: Bytes,
}

impl CapturedRequest {
    /// The multipart boundary, for a multipart request.
    pub fn multipart_boundary(&self) -> Option<&str> {
        self.content_type
            .as_deref()
            .filter(|t| t.starts_with("multipart/"))
            .and_then(multipart_boundary)
    }

    /// The body parsed as JSON. Panics when it isn't JSON.
    pub fn json_body(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or_else(|e| {
            panic!(
                "the request body isn't JSON ({e}): {}",
                String::from_utf8_lossy(&self.body)
            )
        })
    }
}

/// An operation sent with [`Traffic::send`]: its result, the request that went over the wire,
/// and, while recording fixtures, the response body as received.
#[derive(Debug)]
pub struct Sent<R> {
    /// What `store.maintenance().send(…)` returned.
    pub result: Result<R>,
    /// The last request sent for the operation.
    pub request: CapturedRequest,
    /// The response body as received (decompressed), when recording; a streamed response
    /// whole. `None` otherwise.
    pub response: Option<Bytes>,
}

/// The requests sent by a store's request executor.
#[derive(Debug, Clone)]
pub struct Traffic {
    requests: Arc<Mutex<Vec<CapturedRequest>>>,
}

impl Traffic {
    /// Starts keeping the requests of `store`'s request executor.
    pub fn attach(store: &DocumentStore) -> Result<Self> {
        let requests = Arc::new(Mutex::new(Vec::new()));
        let database = store.database().unwrap_or_default().to_owned();
        let kept = Arc::clone(&requests);
        // The handle is dropped: the listener stays for the store's lifetime.
        let _ = store
            .request_executor(None)?
            .on_before_request(move |args| {
                let request = capture(args.request, &database);
                kept.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .push(request);
            });
        Ok(Self { requests })
    }

    /// Every request sent so far, oldest first.
    pub fn requests(&self) -> Vec<CapturedRequest> {
        self.requests
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    }

    /// Sends `operation` with `store.maintenance()` and returns its result with its traffic.
    /// Panics when no request was sent.
    pub async fn send<O: MaintenanceOperation>(
        &self,
        store: &DocumentStore,
        operation: O,
    ) -> Sent<<O::Command as RavenCommand>::Result> {
        let before = self.requests().len();
        let (result, response) = if recording() {
            let (operation, response) = Teed::new(operation);
            let result = store.maintenance().send(operation).await;
            (result, response.take())
        } else {
            (store.maintenance().send(operation).await, None)
        };
        let request = self.requests()[before..]
            .last()
            .cloned()
            .expect("the operation sent a request");
        Sent {
            result,
            request,
            response,
        }
    }
}

fn capture(request: &RavenRequest, database: &str) -> CapturedRequest {
    let url = &request.url;
    let path = url
        .find("/databases/")
        .map_or(url.as_str(), |at| &url[at..]);
    let path = match path.strip_prefix(&format!("/databases/{database}/")) {
        Some(rest) => format!("/databases/{{database}}/{rest}"),
        None => path.to_owned(),
    };
    CapturedRequest {
        method: request.method.to_string(),
        path,
        content_type: request
            .headers
            .get(http::header::CONTENT_TYPE)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned),
        body: request
            .body
            .as_ref()
            .map(|body| body.as_bytes().clone())
            .unwrap_or_default(),
    }
}

/// The response body a [`Teed`] operation kept.
#[derive(Debug, Clone, Default)]
pub struct KeptResponse(Arc<Mutex<Option<Bytes>>>);

impl KeptResponse {
    fn keep(&self, body: Bytes) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Some(body);
    }

    /// The kept body, if a response was read (also when the operation then failed).
    pub fn take(&self) -> Option<Bytes> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner).take()
    }
}

/// An operation whose command keeps the response body as received, then hands the response
/// to the operation's own command unchanged.
pub struct Teed<O> {
    operation: O,
    response: KeptResponse,
}

impl<O> Teed<O> {
    /// Wraps `operation`; the body lands in the returned [`KeptResponse`].
    pub fn new(operation: O) -> (Self, KeptResponse) {
        let response = KeptResponse::default();
        (
            Self {
                operation,
                response: response.clone(),
            },
            response,
        )
    }
}

impl<O: MaintenanceOperation> MaintenanceOperation for Teed<O> {
    type Command = TeedCommand<O::Command>;

    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command> {
        Ok(TeedCommand {
            inner: self.operation.get_command(conventions)?,
            response: self.response.clone(),
        })
    }
}

/// The command of a [`Teed`] operation: the operation's own command, which builds the request
/// and reads the response.
pub struct TeedCommand<C> {
    inner: C,
    response: KeptResponse,
}

/// Reads the whole body, keeps it, and returns the same response for the inner command.
async fn tee(kept: &KeptResponse, response: RavenResponse) -> Result<RavenResponse> {
    let url = response.url().to_owned();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.bytes().await?;
    kept.keep(body.clone());
    Ok(RavenResponse::from_bytes(url, status, headers, body))
}

impl<C: RavenCommand> RavenCommand for TeedCommand<C> {
    type Result = C::Result;

    fn is_read_request(&self) -> bool {
        self.inner.is_read_request()
    }

    fn response_type(&self) -> ResponseType {
        self.inner.response_type()
    }

    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest> {
        self.inner.create_request(node)
    }

    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()> {
        if let Some(body) = response {
            self.response.keep(Bytes::copy_from_slice(body));
        }
        self.inner.set_response(response, from_cache)
    }

    async fn set_response_raw(&mut self, response: Option<RavenResponse>) -> Result<()> {
        let response = match response {
            Some(response) => Some(tee(&self.response, response).await?),
            None => None,
        };
        self.inner.set_response_raw(response).await
    }

    async fn process_response(
        &mut self,
        cache: &HttpCache,
        response: RavenResponse,
        url: &str,
    ) -> Result<ResponseDisposeHandling> {
        let response = tee(&self.response, response).await?;
        self.inner.process_response(cache, response, url).await
    }

    fn into_result(self) -> C::Result {
        self.inner.into_result()
    }

    fn can_cache(&self) -> bool {
        self.inner.can_cache()
    }

    fn selected_node_tag(&self) -> Option<&str> {
        self.inner.selected_node_tag()
    }

    fn raft_unique_request_id(&self) -> Option<&str> {
        self.inner.raft_unique_request_id()
    }

    fn on_response_failure(&mut self, status: http::StatusCode) -> Result<()> {
        self.inner.on_response_failure(status)
    }
}

/// The error a failed [`Sent`] carries; panics when it succeeded.
pub fn expect_error<R: std::fmt::Debug>(sent: &Sent<R>) -> &Error {
    match &sent.result {
        Ok(result) => panic!("expected an error, got {result:?}"),
        Err(error) => error,
    }
}
