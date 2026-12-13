# ADR-0011: Subscriptions

- **Status:** Accepted
- **Date:** 2026-12-11
- **Related:** PLAN.md §4, Phase 6; ADR-0001 (session model), ADR-0007 (transport and
  commands), ADR-0008 (TLS on the Changes API)

## Context

A data subscription worker (`Raven.Client/Documents/Subscriptions/AbstractSubscriptionWorker.cs`,
`SubscriptionWorker.cs`) talks to the server over a raw TCP connection, not HTTP:

1. `GetTcpInfoForRemoteTaskCommand` (or the legacy `GetTcpInfoCommand`) returns the node's TCP
   URLs and, on a secured server, the server certificate to pin.
2. `TcpUtils.ConnectSecuredTcpSocket` connects, wraps the socket in TLS with the store's client
   certificate, and validates the server by comparing its certificate with the pinned one.
3. `TcpNegotiation.NegotiateProtocolVersion` exchanges `TcpConnectionHeaderMessage` /
   `TcpConnectionHeaderResponse` JSON objects until both sides agree on a protocol version
   (53000 for subscriptions in 6.2 and 7.2) and on zstd compression (`LicensedFeatures`).
4. The client writes its `SubscriptionWorkerOptions`, the server answers with a
   `ConnectionStatus` message, then sends batches (`Data`, `Includes`, `CounterIncludes`,
   `TimeSeriesIncludes`, `EndOfBatch`); the client acknowledges each batch
   (`{"Type":"Acknowledge","ChangeVector":…}`) and the server confirms (`Confirm`). Messages
   are JSON objects written one after another, with whitespace heartbeats between them.

C# processes a batch while it reads the next one, retries recoverable errors (moved
subscription, node down) on its own, and stops on the others. The user's code is a
`Func<SubscriptionBatch<T>, Task>`; `Run` returns the task that ends when the worker stops.
Batches hand out `SubscriptionBatch<T>.OpenAsyncSession()`, a session that already tracks the
batch's documents and includes.

The Rust client needs the same wire format byte for byte, TLS from the store's
[`Certificate`] without a second TLS stack (as in ADR-0008), `Send` futures and no `unsafe`.

## Options

### Option 1: a worker task per `run`, the processor a closure returning a future

`SubscriptionWorker<T>::run(|batch| async move { … })` spawns one Tokio task that owns the
connection and runs the C# loop; each batch runs the processor in a task of its own while the
connection task reads on. `run` returns a `SubscriptionRun` future for the task's result.
Hooks (`on_after_acknowledgment`, `on_subscription_connection_retry`,
`on_unexpected_subscription_error`, `on_established_subscription_connection`, `on_closed`)
are closures registered on the worker, returning an `EventRegistration` like the store's
events.

### Option 2: a `Stream` of batches the caller acknowledges

`worker.batches()` yields `SubscriptionBatch<T>` and the caller calls `batch.ack().await`.
Closer to idiomatic Rust streams, but the acknowledgment, the read-ahead and the reconnect
logic would depend on how the caller drives the stream; a forgotten `ack` stalls the
subscription, and nothing in C# maps onto it.

## Decision

Option 1, ported from `AbstractSubscriptionWorker`, with these choices:

- **Transport.** `util::tcp_utils` connects with `tokio::net::TcpSocket` (no delay, the
  options' buffer sizes) and, for `https` servers, `tokio-rustls` on the rustls build reqwest
  already uses (aws-lc-rs; TLS 1.3 and 1.2). The server certificate is checked like C#'s
  `TcpUtils` callback: its DER bytes must equal the certificate in the TCP info, and the
  handshake signatures are verified with the provider's algorithms. The client certificate
  comes from `Certificate::client_auth`. No new crates: `tokio-rustls` was already in the tree
  through reqwest.
- **Framing.** `util::tcp_json_stream` scans the incoming bytes for complete JSON objects
  (string and escape aware), skips the whitespace heartbeats, and applies the
  `ConnectionStreamTimeout` to each read. With compression negotiated, both directions go
  through `zstd`'s streaming encoder and decoder, flushing after each message like C#'s
  `ZstdStream`.
- **Negotiation.** `server_wide::tcp` ports `TcpConnectionHeaderMessage` (the version tables
  of 6.2.24, including C#'s quirk of advertising protocol 50000 for subscription 51000) and
  `TcpNegotiation`; the subscription-specific statuses and the `Drop` message live in
  `documents::subscriptions::connection`.
- **Worker.** `SubscriptionWorker<T>` is a handle on shared state; the background task holds
  it too. `close()` cancels, disconnects and waits up to 60 seconds (C#'s `DisposeAsync`);
  `close_without_waiting()` doesn't wait. Dropping every handle (the worker and the
  `SubscriptionRun`) cancels the worker. A worker runs once, as in C#. The store keeps weak
  references to its workers and closes them (waiting up to 3 seconds) in `DocumentStore::close`,
  after returning HiLo ranges, as C#'s `Dispose` does.
- **Errors.** The reconnect rules are C#'s `CheckIfShouldReconnectWorker`; an error the worker
  cannot recover from ends `SubscriptionRun` with that error (`SubscriptionInUse`,
  `SubscriptionDoesNotExist`, `SubscriberError` with the processor's error as its source, …);
  `MaxErroneousPeriod` failures end it with an `Aggregate` of the recent errors, formatted like
  .NET's `AggregateException`. A panicking processor counts as a processor error.
- **Batches.** `SubscriptionBatch<T>` is cheap to clone. Its items hold `Doc<T>` handles
  (ADR-0001): `open_session()` registers those same handles in the session, so changing an
  item and calling `save_changes` saves it, as in C#. `T` is any `Document` type
  (`serde_json::Value` for C#'s `dynamic`); revisions use `Revision<T>` through
  `subscription_worker_for_revisions`. Identities are set from `@metadata.@id` like the
  session does.
- **Generated RQL.** `create_for::<T>()` writes `from '{collection}' as doc`, plus
  `(Revisions = true)` for revisions and the include clause. C# separates the include clause
  with `Environment.NewLine`; this port always uses `"\n"`, which is what C# produces on Linux
  servers and clients and which the server treats the same.

## Consequences

- Phase 6b ports `TcpConnectionHeaderMessage.cs`, `TcpNegotiation.cs`, `TcpUtils.cs` (the
  subscription use; the replication helpers are not needed by the client), the subscription
  commands, `DocumentSubscriptions.cs`, `SubscriptionWorker.cs`,
  `AbstractSubscriptionWorker.cs` and `SubscriptionBatch*.cs`.
- Counter and time-series includes reach the batch (`counter_includes()`,
  `time_series_includes()`) and `open_session()` registers them in the session with the
  functions queries use (`register_counters_by_source`, `register_time_series`), as
  `LoadDataToSession` does.
- `AbstractSubscriptionWorker`'s virtual methods have one implementation here,
  `SubscriptionWorker<T>`'s. The other one, `ShardedSubscriptionWorker`, is part of the server
  (an orchestrator reads from its shards with it) and no client runs it. A worker on a sharded
  database talks to an orchestrator with the regular protocol.
- C# registers the store's request events on the single-node executor a worker creates for
  its batch sessions (`_store.RegisterEvents`). This port registers request events per
  executor in `on_request_executor_created` handlers, so the worker runs those handlers for
  its executor.
- `OnDisposed` is `on_closed`: it runs once when the worker is closed (`close`,
  `close_without_waiting`, the store closing), not when a worker is only dropped.
- `SubscriptionTryout` is ported as a DTO. C# declares it `internal` and no client (C#,
  Node.js, Java) has a command for the server's `subscriptions/try` endpoint.
- Both lines use protocol version 53000; a 7.2 change to the header tables lands on `v7.2`.

## Validation

Unit tests cover the header tables, the negotiation (including the drop message), framing
across reads with heartbeats, compression round trips and read timeouts. Integration tests
(`crates/ravendb-client/tests/subscriptions.rs`, ported from the Node.js, Java and Python
clients) run the worker against 6.2 and 7.2 servers, with and without compression, and over
TLS when the secured test server is configured. `tests/sharding.rs` runs a worker on sharded
databases.

## Open questions

- Whether to offer a `Stream` of batches on top of `run` for callers who want to drive the
  worker themselves.
