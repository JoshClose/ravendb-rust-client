# ADR-0007: Transport, commands and operations

- **Status:** Accepted
- **Date:** 2026-12-11
- **Related:** PLAN.md §4.3, §4.4, Phase 1; ADR-0004 (conventions), ADR-0006 (dates)

## Context

Every later feature sends its requests through the same machinery as C#: a `RavenCommand<T>`
builds an `HttpRequestMessage` for a chosen `ServerNode` and parses the response; the
`RequestExecutor` picks the node, adds headers, consults the HTTP cache, retries and fails
over, and refreshes the topology (`Http/RavenCommand.cs`, `Http/RequestExecutor.cs`).
Operations (`IOperation<T>`, `IMaintenanceOperation<T>`, `IServerOperation<T>`) are factories
for commands, sent through executors on the store. The Rust shape of these types is fixed
here, before Phase 1 builds them, because every later phase implements them hundreds of times.

## Decision

Port the C# structure one to one, with these Rust shapes.

### Requests and responses

The public API uses the `http` crate's types (stable 1.x), never `reqwest`'s, so a reqwest
upgrade is not a breaking change.

```rust
pub struct RavenRequest {          // http::request_builder-like, built by commands
    pub method: http::Method,
    pub url: String,               // absolute: node.url + path + query, built exactly as C# does
    pub headers: http::HeaderMap,
    pub body: Option<RequestBody>, // Json(Bytes) | Bytes(Bytes) | later: Stream for attachments
}
pub struct RavenResponse { /* status, headers, and the body, readable once */ }
impl RavenResponse {
    pub fn status(&self) -> http::StatusCode;
    pub fn headers(&self) -> &http::HeaderMap;
    pub async fn bytes(self) -> Result<bytes::Bytes>;      // decompressed
    pub fn into_stream(self) -> impl Stream<Item = Result<Bytes>> + Send; // Raw responses
}
```

### `RavenCommand`

```rust
pub trait RavenCommand: Send {
    type Result: Send;
    fn is_read_request(&self) -> bool;
    fn response_type(&self) -> ResponseType { ResponseType::Object }   // Empty | Object | Raw
    fn create_request(&self, node: &ServerNode) -> Result<RavenRequest>;
    /// Object responses. `None` = 404 or an empty body (C# passes null).
    fn set_response(&mut self, response: Option<&[u8]>, from_cache: bool) -> Result<()>;
    /// Raw responses (streams); the default returns Error::NotSupported.
    fn set_response_raw(&mut self, response: Option<RavenResponse>)
        -> impl Future<Output = Result<()>> + Send { … }
    /// Port of ProcessResponse. The default reads Object bodies, caches them and calls
    /// set_response; HEAD and conditional commands override it to inspect status and headers.
    fn process_response(&mut self, cache: &HttpCache, response: RavenResponse, url: &str)
        -> impl Future<Output = Result<ResponseDisposeHandling>> + Send { … }
    fn into_result(self) -> Self::Result where Self: Sized;
    // C# virtual properties, as defaulted methods:
    fn timeout(&self) -> Option<Duration> { None }
    fn can_cache(&self) -> bool { true }
    fn can_cache_aggressively(&self) -> bool { true }
    fn can_read_from_cache(&self) -> bool { true }
    fn selected_node_tag(&self) -> Option<&str> { None }
    fn raft_unique_request_id(&self) -> Option<&str> { None }   // IRaftCommand
    fn on_response_failure(&mut self, response_status: http::StatusCode) {}
}
pub trait BroadcastCommand: RavenCommand { fn prepare_to_broadcast(&self) -> Self where Self: Sized; }
```

- Responses are parsed with serde straight from the body bytes. The HTTP cache stores bytes
  keyed by URL with the change vector from the `ETag` header, so a 304 replays the cached
  bytes through `set_response(…, from_cache = true)`.
- What C# keeps on the command for the executor's own use (`FailedNodes`, `StatusCode`,
  `NumberOfAttempts`, `FailoverTopologyEtag`, `Etag`) lives in executor-private
  per-execution state instead, so command types stay plain data.
- `RavenCommand` uses return-position `impl Future + Send`, so commands are generic, not
  `dyn`. Every executor future is `Send`, so it can run in spawned tasks.

### `RequestExecutor`

```rust
impl RequestExecutor {
    pub async fn execute<C: RavenCommand>(&self, command: &mut C,
                                          session_info: Option<&SessionInfo>) -> Result<()>;
    pub async fn execute_on_node<C: RavenCommand>(&self, command: &mut C, node: &ServerNode,
        node_index: Option<usize>, session_info: Option<&SessionInfo>, should_retry: bool) -> Result<()>;
    pub fn conventions(&self) -> &DocumentConventions;
    pub fn cache(&self) -> &HttpCache;
    pub async fn preferred_node(&self) -> Result<(usize, ServerNode)>;
    pub async fn update_topology(&self, parameters: UpdateTopologyParameters) -> Result<bool>;
    // plus the other public members of RequestExecutor.cs, renamed per the porting guide
}
```

- `RequestExecutor` is shared as `Arc<RequestExecutor>`. Mutable state (the node selector,
  topology, client configuration) sits behind short-lived `std::sync` locks or atomics,
  never held across `.await`. Background work (the topology timer, health checks, the
  fastest-node speed test) runs in tokio tasks holding a `Weak` reference, stopped by
  `close()` and by drop.
- Construction never needs a runtime; tasks start lazily on the first request.
- Commands run as `executor.execute(&mut cmd, None).await?; let r = cmd.into_result();`.

### Operations

```rust
pub trait Operation: Send + Sync {        // IOperation<T>
    type Command: RavenCommand;
    fn get_command(&self, store: &DocumentStore, conventions: &DocumentConventions,
                   cache: &HttpCache) -> Result<Self::Command>;
}
pub trait MaintenanceOperation: Send + Sync {  // IMaintenanceOperation<T>
    type Command: RavenCommand;
    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command>;
}
pub trait ServerOperation: Send + Sync {       // IServerOperation<T>
    type Command: RavenCommand;
    fn get_command(&self, conventions: &DocumentConventions) -> Result<Self::Command>;
}
```

- `store.operations()`, `store.maintenance()` and `store.maintenance().server()` return
  cheap executor values, with `for_database(name)` as in C#.
- `send(op)` returns the command's result. C# overloads `SendAsync` for operations whose
  result is `OperationIdResult` to return an `Operation` handle; Rust has no overloads, so
  that is `start(op) -> Result<Operation>`, and the handle's `wait_for_completion()` polls
  (Phase 6 switches it to the Changes API).

### The store, conventions and errors

- `DocumentStore::builder().urls([…]).database("db").conventions(c).certificate(cert)
  .initialize()?` mirrors `new DocumentStore { … }.Initialize()`. `initialize` is
  synchronous, as in C#; `DocumentStore` is a cheap `Clone` (an `Arc`). `close().await`
  is the explicit `Dispose`.
- `DocumentConventions` is built with `DocumentConventions::builder()` and immutable after
  `build()`, which gives C#'s "frozen after initialize" rule by construction. Closures
  (collection names, id generation) are `Arc<dyn Fn … + Send + Sync>`.
- `ravendb_client::Error` and `Result<T>` live in `exceptions` and are re-exported at the
  root (porting guide §5). Transport errors keep the underlying error only as a boxed
  `source`, so no dependency's type is part of the public API.
- The `Raven-Client-Version` header is `RAVENDB_CLIENT_VERSION` (`MAJOR.MINOR.PATCH` of the
  upstream pin, as the Node.js, Python and Java clients send).
- Query strings are built in C#'s order with an encoder that matches `WebUtility.UrlEncode`
  byte for byte (space as `+`, uppercase hex, `-_.!*()` unescaped).

### Dependencies

`reqwest` (rustls, gzip, zstd, stream, no default features), `http`, `bytes`, `tokio`,
`futures-util`, `serde`, `serde_json`, `thiserror`, `tracing`, `chrono`, `uuid`.
TLS client certificates load from PEM; PFX support can follow in a later phase.

## Consequences

- Every command in later phases is a struct implementing `RavenCommand`, with unit tests on
  `create_request` (method, URL, headers, body) and `set_response` (captured JSON).
- HEAD-style and streaming commands override `process_response` or `set_response_raw`; the
  rest only implement `create_request` and `set_response`.
- Public signatures mention `http` and `bytes` types, both stable 1.x crates.

## Refinements made while building Phase 1

Recorded here so the ADR matches the code; none changes the decision.

- `set_response` has a default (it reports an invalid response, as C#'s base method does).
- There is no `BroadcastCommand` trait. Commands get a defaulted
  `prepare_to_broadcast() -> Option<Self>`: the executor needs a runtime check, and Rust has
  no specialization.
- `into_result` returns `T` for commands whose result is always present (documented to
  panic if called before a successful `execute`) and `Option<T>` where C# can leave
  `Result` null.
- C#'s `Operation` class is `OperationHandle`, so it doesn't clash with the `Operation`
  trait. `start(op)` returns it.
- `DocumentConventions::builder().build()` returns `Result`; `RequestExecutor::create`
  validates URLs up front, where C# reports bad URLs from the first topology update.
- The first topology update runs on the first request, so building a store needs no runtime.
- `ClusterRequestExecutor` wraps an `Arc<RequestExecutor>` and derefs to it.
- When every node fails during the first topology update the error is
  `Error::AllTopologyNodesDown`, where C# throws an `AggregateException`.
