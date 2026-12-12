# ADR-0008: Changes API transport

- **Status:** Accepted
- **Date:** 2026-12-11
- **Related:** PLAN.md §4.3, Phase 6; ADR-0007 (transport, commands and operations)

## Context

The Changes API (`Raven.Client/Documents/Changes/`) keeps one WebSocket per database, or per
database and node, open to `{node}/databases/{db}/changes?throttleConnection=false`. The client
sends JSON commands (`{"CommandId":1,"Command":"watch-doc","Param":"users/1"}`); the server
answers with JSON arrays of notifications and confirmations. C# opens the socket with
`ClientWebSocket.ConnectAsync(url, RequestExecutor.HttpClient, token)` on .NET 7 and later, so
the WebSocket shares the request executor's `HttpClient`, its client certificate and its
server-certificate validation (`AbstractDatabaseChanges.CreateClientWebSocket`).

The Rust client's HTTP stack is reqwest 0.13 on rustls (aws-lc-rs, with
`rustls-platform-verifier` for the system roots). `http_client_factory::create_http_client`
builds the client from the store's [`Certificate`]: `identity()` for the client certificate
and `tls_certs_merge(trusted CAs)` for private CAs (ADR-0007). A secured server needs both on
the WebSocket too, with the same result as for HTTP requests: a certificate that works for
`store.operations()` must work for `store.changes()`.

Requirements:

- the same rustls configuration (client identity, platform roots plus the store's trusted CAs)
  as the HTTP client, built from the same `Certificate`, without a second copy of the TLS setup;
- no `unsafe`, no OpenSSL, and nothing that pulls in a second TLS stack;
- `Send` futures on tokio;
- a public API that exposes no WebSocket crate types.

## Options

### Option 1: reqwest's HTTP/1.1 upgrade plus tokio-tungstenite on the upgraded connection

Send the WebSocket handshake (`Connection: Upgrade`, `Upgrade: websocket`,
`Sec-WebSocket-Version: 13`, a `Sec-WebSocket-Key`) as an ordinary reqwest request on a client
built like the executor's (`identity`, `tls_certs_merge`) plus `http1_only()`, check the `101`
status and `Sec-WebSocket-Accept`, take the connection with `Response::upgrade()`, and run
`tokio_tungstenite::WebSocketStream::from_raw_socket(upgraded, Role::Client, None)` on it.
tokio-tungstenite is used with `default-features = false, features = ["handshake"]`: framing
and the key helpers only, no TLS features.

- Pros: one TLS stack and one place that turns a `Certificate` into rustls settings. Proxy and
  DNS behavior match the HTTP requests. A refused upgrade is an ordinary HTTP response, so
  the server's JSON error (`DatabaseDoesNotExistException`, for example) goes through the
  exception dispatcher like any other request.
- Cons: the client must be HTTP/1.1-only (with ALPN, a TLS server would pick h2, where the
  upgrade doesn't exist), so it is a second reqwest client next to the executor's. It shares
  the TLS settings but not the connection pool. The handshake headers are built by hand (about
  30 lines).

### Option 2: tokio-tungstenite's own rustls connector

`connect_async_tls_with_config(url, None, false, Some(Connector::Rustls(config)))`, with a
`rustls::ClientConfig` built for the purpose.

- Pros: the handshake is the library's.
- Cons: reqwest doesn't expose its rustls `ClientConfig`, so the identity, the platform
  verifier and the extra roots would be set up a second time, with direct dependencies on
  rustls and rustls-platform-verifier pinned to whatever reqwest uses. Two copies of the TLS
  configuration can drift apart (a CA that works for HTTP but not for changes). A refused
  upgrade becomes a tungstenite `Http` error, which must be decoded separately.

### Option 3: the `reqwest-websocket` crate

A wrapper that does what Option 1 does by hand.

- Pros: less code.
- Cons: support for reqwest 0.13 lags its releases, and it is one more crate whose updates
  block reqwest upgrades, for about 30 lines of handshake.

### Option 4: tokio-tungstenite with native-tls

- Cons: a second TLS stack (OpenSSL or SChannel), with certificates converted to PKCS#12 and
  different root handling per platform. It goes against the rustls-only decision of ADR-0007.

## Decision

Option 1. `documents::changes::connection` builds an HTTP/1.1-only reqwest client from the
store's certificate, the same way as the executor's client, upgrades the connection, and runs
tokio-tungstenite on `reqwest::Upgraded`.

## Consequences

- `crates/ravendb-client/Cargo.toml` gains
  `tokio-tungstenite = { version = "0.29", default-features = false, features = ["handshake"] }`
  and the `sink` feature of `futures-util`. Neither appears in the public API.
- Each `DatabaseChanges` holds its own reqwest client, created on the first connection. There
  is one connection per changes instance, so the separate pool costs nothing.
- Subscriptions are `futures_util::Stream`s (`ChangesSubscription<T>`), as PLAN.md asks.
- Both lines: the protocol is the same in 6.2 and 7.2.

## Validation

- Unit tests run the protocol against an in-process WebSocket server (tokio-tungstenite's
  `accept_async`): subscribing, reference counting, confirmations, errors, reconnecting and
  closing.
- Integration tests (`tests/changes.rs`) pass against 6.2.24 and 7.2.11, including a server
  restart and, when the TLS test server is configured, `can_connect_using_https`.

## Open questions

- If reqwest ever exposes its rustls configuration, Option 2 could share it, and the hand-built
  handshake could go.

[`Certificate`]: ../../crates/ravendb-client/src/http/certificate.rs
